import type {
  AgentSetting,
  AgentValues,
  By,
  HarnessDescriptor,
  HarnessCaps,
  HarnessId,
  HistoryOf,
  HarnessMode,
  IntegratedCommand,
  ReviewTarget,
  IntegratedEvent,
  IntegratedEventBody,
  IntegratedFileChange,
  IntegratedHistory,
  IntegratedHistoryOptions,
  IntegratedImage,
  IntegratedLimitWindow,
  IntegratedPlanStep,
  IntegratedPoint,
  IntegratedPoints,
  IntegratedPreview,
  IntegratedQuestion,
  IntegratedRunsOn,
  IntegratedSentNow,
  IntegratedSettings,
  IntegratedSnapshot,
  IntegratedStartOptions,
  IntegratedStarted,
  IntegratedToolKind,
  IntegratedTrustOptions,
  IntegratedWentBack,
  MessageSender,
  PermissionChoice,
  PermissionOffer,
  SignInOptions,
  SignInOutcome,
} from "$lib/core";

/** A call the window made on an integrated session, as the fake kept it. */
export type IntegratedCall =
  | { method: "start"; options: IntegratedStartOptions; id: string }
  | { method: "trust"; options: IntegratedTrustOptions }
  | { method: "signIn"; options: SignInOptions }
  | { method: "signInCancel"; id: string }
  | { method: "serverSignIn"; id: string; server: string }
  | {
      method: "send";
      id: string;
      message: string;
      text: string;
      images: IntegratedImage[];
      answering?: string[];
      userRequest?: string;
    }
  | { method: "interrupt"; id: string }
  | { method: "sendNow"; id: string }
  | { method: "withdraw"; id: string; message: string }
  | { method: "run"; id: string; command: string; text: string; offered: boolean }
  | { method: "stopCommand"; id: string; command: string }
  | { method: "compact"; id: string; instructions: string | null }
  | { method: "review"; id: string; target: ReviewTarget }
  | {
      method: "answer";
      id: string;
      request: string;
      choice: PermissionChoice;
      message: string | null;
      mark?: string;
    }
  | { method: "reply"; id: string; request: string; answers: string[][] | null; mark?: string }
  | {
      method: "configure";
      id: string;
      settings: { policy?: import("../src/lib/coreTypes").Policy; model?: string; mode?: string; effort?: string; readsOnly?: boolean; agent?: AgentValues };
    }
  | { method: "snapshot"; id: string }
  | { method: "history"; options: IntegratedHistoryOptions }
  | { method: "historyImages"; of: HistoryOf; refs: string[] }
  | { method: "rewindPoints"; id: string }
  | { method: "rewindPreview"; id: string; message: string }
  | { method: "rewind"; id: string; message: string; conversation: boolean; files: string[] | null }
  | { method: "rewindUndo"; id: string }
  | { method: "held"; options: IntegratedHistoryOptions }
  | { method: "stop"; id: string };

/** How the scripted agent behaves. `holding`: it takes no message while a
    turn runs, so the fake holds each one and hands one over only when no
    turn runs and the agent has named the last one handed over, as the core
    does for such an agent. `mints`: it makes its own conversation ids, so
    a fresh start says none and `ready` says the agent's. */
export interface FakeIntegratedOptions {
  /** Harnesses the core describes beside Claude Code and Codex. A session
      of one behaves by what its description says it can do, and otherwise
      speaks as Claude Code does. */
  policies?: HarnessDescriptor["conversationPolicies"] | null;
  harnesses?: HarnessDescriptor[];
  holding?: boolean;
  /** The core neither numbers its events nor marks the snapshot's place
      among them, as an older core does not. */
  unmarked?: boolean;
  /** The user's own Claude Code figure to compact at wins over any start
      gives, as the core finds where it is set. */
  compactsAsSet?: boolean;
  mints?: boolean;
  /** A mode the agent reports from its own configuration, whatever the
      start asked for, and which the list of modes does not hold. */
  ownMode?: string;
  /** The mode the user's own settings start a session in when the start
      names none: Default for Claude Code and Codex's own pair, unless it
      says. */
  defaultMode?: string;
  /** Keeps the sessions across a reload of the page, as the core keeps
      them while a window reloads: every call made on the fake is kept in
      the page's session storage under this key and played again when the
      fake is made anew. The calls a window made are its own, so a fake
      made anew starts with none. */
  keep?: string;
}

/** A scripted integrated session behind the seam, for the unit tests and
    the browser tests alike. The commands check what the core checks and
    the events follow the core's rules: a sent message is echoed with its
    text, messages are pending until a turn names them, the state is
    derived from the events, an answer is told, tool calls left open close
    when their turn or subagent ends, housekeeping tasks never keep the
    session working, a task the agent says it reports keeps the session
    working until its report's turn ends, long output is cut down and says
    so, and a snapshot holds what a window that comes late cannot read
    elsewhere, the account's last limits among it. `ready` goes out before
    `start` returns, as it may from the core, and an interrupt's end of
    turn comes after the call. What the agent says within a turn is the
    test's to script, through `emit` and the helpers built on it. A session
    started with no model says the model it resolved its default to, as the
    core does. A session of Codex is shaped as the core's Codex driver says
    one is: it makes its own ids, offers its own models and modes, and
    withdraws what a turn asked when the turn ends, with no answer. */
export interface FakeIntegrated {
  /** The harnesses the core describes: Claude Code and Codex, as the real
      one does. */
  harnesses(): HarnessDescriptor[];
  /** Every call, in order. */
  calls: IntegratedCall[];
  /** Everything said so far, in order. */
  events: IntegratedEvent[];
  /** Folders a start refuses until they are trusted. */
  untrusted: Set<string>;
  trustTargets: Map<string, string>;
  /** Folders a start refuses unless a trust let that one start go, as the
      core does the chats folder while it holds files Chord did not write. */
  everyStart: Set<string>;
  /** The messages handed over to a holding agent, in order. */
  handed: string[];
  /** Sessions started while this holds say they are ready only when the
      test says so, through `ready`. */
  holdReady: boolean;
  keepsBriefings: boolean;
  /** The runs that read only as a precaution of their start. */
  precautions: Set<string>;
  /** A compaction asked for is refused with this, while it is set. */
  compactRefusal: string | null;
  /** The computer the machine names behind what is done while this is
      set, as another computer's client: on a message's first event and on
      its withdrawal, on an answer and on an end. */
  by: By | null;
  /** The page a sign-in to an MCP server hands the window, and the refusal
      it fails with instead, while that is set. */
  serverSignInPage: string;
  serverSignInRefusal: string | null;
  /** A fork asked for is refused with this, in the harness's words, while
      it is set. */
  forkRefusal: string | null;
  /** Each conversation a fork started, with the conversation it went on
      from and the message it was forked before, null for the end. */
  forked: Map<string, { from: string; message: string | null }>;

  /** Starts a session, or with `fork` forks the conversation of a running
      one, refused as the core refuses it: one not at rest, a harness that
      cannot fork, or cannot at a message, and a message not in its
      transcript. The fork's transcript is the original's as far as the
      message, or whole; the original is left as it was. With `forked` it
      starts a fork nothing was said in again, under the id it names. */
  start(options: IntegratedStartOptions, host?: string): IntegratedStarted;
  trust(options: IntegratedTrustOptions): void;
  /** A sign-in runs until the test ends it through `signedIn`, or the
      window cancels it, as one waits on the browser. */
  signIn(options: SignInOptions): Promise<SignInOutcome>;
  signInCancel(id: string): boolean;
  /** Ends the sign-in running under `id` the way given, by default signed
      in. False when none runs. */
  signedIn(id?: string, outcome?: SignInOutcome): boolean;
  /** With `answering`, each question or page offered to open that is
      named and open in a session whose harness takes a message in place
      of an answer and interrupts to send now, and that is not holding, is
      settled by the message right after it is sent, as the core does for
      Claude Code. In one whose harness steers instead, with a running
      turn that waits on those questions alone, no command of the user's
      waiting or running and no record of one on its way, the waiting
      messages are steered into the turn, and the questions are settled
      once they are taken, as the core does for Codex. */
  send(
    id: string,
    message: string,
    text: string,
    images?: IntegratedImage[],
    answering?: string[],
    userRequest?: string,
    sender?: MessageSender | null,
  ): void;
  interrupt(id: string): void;
  /** Asks the agent to compact: once no turn runs, it compacts in a turn
      that names no message. Codex takes no instructions for it. */
  compact(id: string, instructions?: string): void;
  /** Asks the agent to review code, refused as the core refuses it: an
      agent that does not review, or while a turn runs. The review starts
      a turn at once, saying what it reviews as Codex words it; a test
      ends it with `reviewed` and `endTurn`. */
  review(id: string, target: ReviewTarget): void;
  /** Starts signing in again to an MCP server, as Codex does: the page to
      open, with the note turned to signing in. */
  serverSignIn(id: string, server: string): string;
  /** Sends the waiting messages now, refused as the core refuses it: a
      holding agent, or one shaped as Codex, has them steered into its
      turn and taken, in order, saying it delivers them; another has its
      turn interrupted, then starts one for them all, saying it stopped. */
  sendNow(id: string): IntegratedSentNow;
  /** While set, the messages steered into a turn are taken only on
      `releaseSteers`, as an agent that takes its time answers. */
  holdSteers: boolean;
  releaseSteers(): void;
  /** Takes back a message the agent has not taken, or a command that
      waits; it is withdrawn. */
  withdraw(id: string, message: string): void;
  /** Runs a line the user typed after a `!`, under an id the window chose,
      refused as the core refuses it. One command runs at a time: it waits
      behind one that runs, and in a session of Codex behind a running
      turn too, and runs once that is over. Claude Code's runs while a turn
      does. It keeps the session as it is, idle or working. `offered`
      says the agent offered the line, kept on the call. */
  run(id: string, command: string, text: string, offered?: boolean): void;
  /** Stops a running command; it ends stopped, with its output so far,
      after the call. */
  stopCommand(id: string, command: string): void;
  /** The next piece of a running command's output. */
  commandOutput(id: string, command: string, delta: string): void;
  /** A running command ends: by default done, exiting 0, with the output
      it streamed. */
  finishCommand(
    id: string,
    command: string,
    options?: {
      state?: "done" | "stopped" | "timedOut" | "failed";
      exitCode?: number | null;
      output?: string;
      truncated?: boolean;
      error?: string | null;
    },
  ): void;
  /** While set, a message taken back is withdrawn and the asking then
      fails with this, as when the answer is lost on the way. */
  withdrawAnswer: string | null;
  /** With `mark`, only the request put with it is answered, by this and by
      `reply`. */
  answer(id: string, request: string, choice: PermissionChoice, message?: string, mark?: string): void;
  reply(id: string, request: string, answers: string[][] | null, mark?: string): void;
  configure(
    id: string,
    settings: { policy?: import("../src/lib/coreTypes").Policy; model?: string; mode?: string; effort?: string; readsOnly?: boolean; agent?: AgentValues },
  ): IntegratedRunsOn;
  snapshot(id: string): IntegratedSnapshot;
  /** Whether a session is here, as the core's integrated sessions hold it. */
  holds(id: string): boolean;
  /** What the agent wrote down of a conversation, as the core reads it
      back: the messages it took, its turns with the model each ran on,
      and what it said and did in whole, each with when; nothing of what
      only streamed. Codex names no model on a turn and keeps no plan's
      steps, and a thread it does not have is an error, in the core's
      words; so is a conversation Claude Code wrote no transcript of. */
  history(options: IntegratedHistoryOptions): Promise<IntegratedHistory | null>;
  /** The images of a history read with its images apart, by their refs,
      as the core reads them again from its transcript; null for one it
      no longer holds. */
  historyImages(of: HistoryOf, refs: string[]): Promise<(IntegratedImage | null)[]>;
  /** Reads histories with their images inside whatever is asked, as a
      core from before images came apart does. */
  imagesInside(): void;
  /** Where the session's conversation can go back to, as the core says:
      every message of the user's in its transcript as it is kept now,
      oldest first. Of Claude Code's, one before the conversation was last
      compacted cannot, and files can go back where `files` holds what
      putting them back would change. Of Codex's, one taken into a turn
      already running cannot, files never can, and a thread in `older`
      cannot at all. */
  rewindPoints(id: string): IntegratedPoints;
  /** What putting the files back as they were before a message would
      change, from `files`, refused as the core refuses it. */
  rewindPreview(id: string, message: string): IntegratedPreview;
  /** Goes back to before a message, refused as the core refuses it: a
      session not at rest, a message it cannot go back to, files it cannot
      put back, or files to put back that `files` now names and the ones
      passed, those the user was shown, do not. The transcript is read as
      far as the message from then on, as the core holds it, and a Claude
      Code conversation is held until a turn takes a message in it. Claude Code's session ends and one is started
      again under a new id, on the same conversation, a new one for the
      first message, or with `rewindFallback` set on the conversation
      whole; Codex's goes on. `rewound` follows on the session that goes
      on. */
  rewind(
    id: string,
    message: string,
    what: { conversation: boolean; files: string[] | null },
  ): IntegratedWentBack;
  /** Whether a Claude Code conversation is held at the point it went back
      to: from going back until a turn takes a message in it, or undo. */
  held(options: IntegratedHistoryOptions): boolean;
  /** What the core does as a terminal resumes a Claude Code conversation:
      one held at the point it went back to is refused, as the core refuses
      it, unless `bringBack` says the user agreed, which lets the point
      go. */
  terminalResume(session: string, bringBack: boolean): void;
  /** Undoes the going back that started a Claude Code session, while
      nothing has gone on in it since: it ends, and one is started again on
      the conversation as it was. */
  rewindUndo(id: string): IntegratedWentBack;
  /** What putting the files back as they were before a message of a
      Claude Code session would change, by the message. */
  files: Map<string, IntegratedPreview>;
  /** The Codex threads kept in the older format, which cannot go back. */
  older: Set<string>;
  /** While set, a Claude Code conversation that goes back does not come up
      from there, and is started again whole, saying this. */
  rewindFallback: string | null;
  /** While set, a Claude Code conversation that goes back does not come up
      at all: the session gone back from ends, and the answer says this. */
  rewindFails: string | null;
  stop(id: string): void;
  subscribe(handler: (event: IntegratedEvent) => void): () => void;

  /** Writes a past conversation into the transcript of `session` ahead
      of anything said in it since, as the agent given keeps it: under the
      account's configuration directory `configDir` where one is given,
      and read from there alone. */
  transcript(
    session: string,
    items: IntegratedHistory["items"],
    agent?: "claude-code" | "codex",
    configDir?: string,
  ): void;
  /** Holds what the agent says to every answer and reply until
      `releaseAnswers`, as a core whose agent takes its time does: the call
      is taken and checked at once, and the answer told on release. */
  holdAnswers(): void;
  releaseAnswers(): void;
  /** Holds the answer to every read of a history until `releaseHistory`;
      what is read is what the transcript held when asked. */
  holdHistory(): void;
  releaseHistory(): void;

  /** Says anything at all for a session, under the core's rules. */
  emit(id: string, event: IntegratedEventBody): void;
  /** The agent of a session started while `holdReady` held says it is
      ready. */
  ready(id: string): void;
  /** The agent's commands and skills change, or it says more of which is
      which. */
  commands(id: string, commands: IntegratedCommand[]): void;
  /** Hands events the real core emitted to the window as they are, with
      none of this fake's own rules: a replay of what a driver said. */
  replay(id: string, events: IntegratedEventBody[]): void;
  /** Starts a turn for `messages`: by default all those waiting, or for a
      holding agent the one handed over. */
  startTurn(id: string, messages?: string[]): void;
  /** Ends the running turn, by default with one output token. */
  endTurn(id: string, outcome?: "done" | "interrupted" | "failed", error?: string, output?: number): void;
  /** A whole turn: started for the messages waiting (or by the agent),
      the text streamed in pieces and then whole, and ended. With a
      `parent`, only the subagent's text, with no turn of its own. A
      turn with no `output` tokens is one the model had no part in, as a
      command the agent runs itself. */
  turn(
    id: string,
    text: string,
    options?: { pieces?: number; parent?: string | null; messages?: string[]; output?: number },
  ): void;
  /** A block of thinking, streamed then whole. */
  think(id: string, text: string, options?: { parent?: string | null }): void;
  /** Asks a permission; returns the request's id. Session and always are
      offered only with what they remember. */
  ask(
    id: string,
    tool: string,
    input: unknown,
    options?: {
      held?: string;
      session?: string | null;
      always?: string | null;
      path?: string | null;
      call?: string | null;
      /** It asks because the session reads only. */
      readsOnly?: boolean;
      /** The tool's name as the agent made it, where `tool` is shorter. */
      requested?: string;
      /** Put back after Chord's restart cut it off, as the core puts back
          a request an earlier run left: no cancel is offered, and the
          answer goes to the agent as the user's message. */
      beforeRestart?: boolean;
    },
  ): string;
  /** Asks questions, from within the subagent call `parent` where one is
      given; returns the request's id. A question takes the user's own
      words, is not secret and must be answered unless it says otherwise. */
  question(
    id: string,
    questions: (Omit<IntegratedQuestion, "secret" | "other"> &
      Partial<Pick<IntegratedQuestion, "secret" | "other">>)[],
    parent?: string | null,
    /** Put back after Chord's restart cut it off: the answer goes to the
        agent as the user's message. */
    beforeRestart?: boolean,
  ): string;
  /** A tool call started; returns its id. */
  startTool(
    id: string,
    name: string,
    input: unknown,
    options?: { parent?: string | null; kind?: IntegratedToolKind },
  ): string;
  /** A started tool call finished. */
  finishTool(
    id: string,
    call: string,
    output: string,
    options?: { error?: boolean; changes?: IntegratedFileChange[] },
  ): void;
  /** A tool call from start to finish; returns its id. */
  tool(
    id: string,
    name: string,
    input: unknown,
    output: string,
    options?: {
      parent?: string | null;
      kind?: IntegratedToolKind;
      changes?: IntegratedFileChange[];
    },
  ): string;
  /** A subagent or background task started by a call; returns its id. */
  task(
    id: string,
    call: string | null,
    options?: {
      kind?: "agent" | "shell" | "other";
      background?: boolean;
      ambient?: boolean;
      description?: string;
      /** Its id, for a subagent whose first run's id is its own
          conversation's, which is its thread unless `thread` says another. */
      task?: string;
      /** Its kind as the agent names it apart from the call. */
      role?: string | null;
      /** The name the agent gave it. */
      nickname?: string | null;
      /** The conversation of its own it works in. */
      thread?: string | null;
      prompt?: string | null;
    },
  ): string;
  /** A task ended. It reports in a turn of its own when `reports` says
      so, by default when it is a subagent in the background that was not
      lost. */
  finishTask(
    id: string,
    task: string,
    status?: "completed" | "failed" | "stopped" | "lost",
    summary?: string,
    options?: { reports?: boolean },
  ): void;
  /** The plan, whole. */
  plan(id: string, steps: IntegratedPlanStep[], text?: string | null): void;
  /** The agent compacting by itself, start to finish, with no turn of its
      own: by default because the context window was full. */
  compaction(id: string, reason?: "asked" | "full"): void;
  /** What the conversation takes of the context window, and its size. */
  context(id: string, used: number | null, size: number | null): void;
  /** The account's limits as the agent reports them, whole: each window
      with no model, reset time or severity unless it says otherwise,
      under no plan, taken now by a read. A push names `readAt`, the time
      of the read before it, or null where there was none. The agent is
      the session's. */
  limits(
    id: string,
    windows: (Pick<IntegratedLimitWindow, "kind" | "percent"> & Partial<IntegratedLimitWindow>)[],
    options?: { plan?: string | null; takenAt?: number; readAt?: number | null },
  ): void;
  /** Something the agent says outside a turn. */
  notice(id: string, message: string, level?: "info" | "warning"): void;
  /** The agent drops a message it was sent: refused, discarded or
      cancelled. */
  drop(id: string, message: string, error?: string): void;
  /** The agent stops waiting for a request by itself, as a question of
      Codex's does after a while. */
  expire(id: string, request: string): void;
  /** The core left out streamed pieces because the window fell behind. */
  skip(id: string, pieces: number): void;
  /** The process ends by itself: cleanly, or not, with an error. */
  end(id: string, clean?: boolean): void;
}

/**
 * Builds the fake. Self-contained on purpose: the browser tests hand its
 * source to the page as it is, so it may refer to nothing outside itself.
 */
export function fakeIntegrated(options: FakeIntegratedOptions = {}): FakeIntegrated {
  type Asking = Extract<IntegratedEventBody, { type: "permissionAsked" | "questionAsked" }>;
  type Told = Extract<IntegratedEventBody, { type: "message" }>;
  type Asked = (
    | { kind: "permission"; offers: PermissionOffer[] }
    | { kind: "question"; questions: IntegratedQuestion[] }
  ) & { event: Asking };
  type Task = {
    call: string | null;
    kind: "agent" | "shell" | "other";
    background: boolean;
    ambient: boolean;
  };
  type Held = { message: string; text: string; images: IntegratedImage[] };
  type Ran = Extract<IntegratedEventBody, { type: "command" }>;
  type Session = {
    /** The harness it runs on, and what that harness can do as the core
        describes it. */
    agent: string;
    caps: HarnessCaps;
    /** How it was started, for a start again. */
    started: IntegratedStartOptions;
    sessionId: string | null;
    settings: IntegratedSettings;
    readsOnly: boolean;
    efforts: string[];
    /** Codex's own settings it was set to, by key: speed, summary and web
        search. */
    own: AgentValues;
    /** The web search it was started with. */
    ownStarted: string;
    ready: Extract<IntegratedEventBody, { type: "ready" }> | null;
    /** The ready event, held until the test says the agent is ready. */
    heldReady: Extract<IntegratedEventBody, { type: "ready" }> | null;
    pending: string[];
    /** The first message event of each pending message. */
    told: Map<string, Told>;
    used: Set<string>;
    turn: boolean;
    asked: Map<string, Asked>;
    tasks: Map<string, Task>;
    /** Subagents at work, with the call that started each. */
    subagents: Map<string, string | null>;
    /** The start of each subagent at work, as it went out. */
    starts: Map<string, Extract<IntegratedEventBody, { type: "taskStarted" }>>;
    /** Open tool calls, with the subagent call each belongs to. */
    open: Map<string, string | null>;
    /** How much of each open call's input and output has streamed. */
    streamed: Map<string, number>;
    reporting: boolean;
    compacting: boolean;
    compactAsked: boolean;
    held: Held[];
    handed: string | null;
    /** Codex has the record of a command the agent offered on its way:
        the turn that reads it has not started. */
    recording: boolean;
    /** The commands that wait or run, in the order sent, each as it last
        went out, a running one with its output so far. */
    ran: Map<string, Ran>;
    state: string | null;
    ended: boolean;
    /** How many events went out. */
    seq: number;
    /** The last limits event. */
    limits: Extract<IntegratedEventBody, { type: "limits" }> | null;
    /** When it started, for a conversation it resumed. */
    resumedAt: number | null;
    /** A turn has started in this run. */
    turned: boolean;
    /** What undoing the going back that started it goes back to: the
        conversation, and its transcript as it was then. */
    undo: { conversation: string; transcript: Written[] | null } | null;
  };
  type Written = IntegratedHistory["items"][number];
  // The core's limits on what goes to the window.
  const OUTPUT_KEEP = 64 * 1024;
  const CONTENT_KEEP = 256 * 1024;
  const CAPS = { resumable: true, titles: true, acp: false, integrated: true };
  /** What each harness can do, as the core describes it. */
  const CLAUDE_CODE_CAPS: HarnessCaps = {
    ...CAPS,
    mintsOwnId: false,
    turnSource: "hooks",
    heard: true,
    reportsMode: true,
    goesBack: true,
    filesBack: true,
    forks: true,
    forksAtMessage: true,
    forkCommand: "/branch",
    restartsOnGoingBack: true,
    goesOnAfterLimit: true,
    goesOnFromNotes: true,
    resumesAcrossAccounts: true,
    hasProfiles: false,
    listsModels: false,
    defaultModelOnly: false,
    knowsSubagents: true,
    subagentThreads: false,
    titleFromTerminal: true,
    commands: true,
    compactsWhenAsked: true,
    reviews: false,
    compactsAtFigure: true,
    offersStepTools: true,
    messageClosesQuestions: true,
    turnModels: true,
    sendNow: "interrupts",
    turnUsage: true,
    forgetsInstructions: true,
    keepsSubagentTools: false,
    drawsTurnBullets: true,
    terminalEffort: false,
    quitPresses: 5,
    asksBeforeStart: false,
    coldAfterMinutes: 58,
    startedColdAfterMinutes: 4,
    carries: true,
    goals: "native",
    goalBudget: false,
  };
  const CODEX_CAPS: HarnessCaps = {
    ...CAPS,
    mintsOwnId: true,
    turnSource: "log",
    heard: true,
    reportsMode: false,
    goesBack: true,
    filesBack: false,
    forks: true,
    forksAtMessage: true,
    forkCommand: "/fork",
    restartsOnGoingBack: false,
    goesOnAfterLimit: true,
    goesOnFromNotes: true,
    resumesAcrossAccounts: true,
    hasProfiles: true,
    listsModels: true,
    defaultModelOnly: true,
    knowsSubagents: true,
    subagentThreads: true,
    titleFromTerminal: false,
    commands: true,
    compactsWhenAsked: true,
    reviews: true,
    compactsAtFigure: false,
    offersStepTools: false,
    messageClosesQuestions: true,
    turnModels: false,
    sendNow: "steers",
    turnUsage: true,
    forgetsInstructions: false,
    keepsSubagentTools: true,
    drawsTurnBullets: false,
    terminalEffort: false,
    quitPresses: 0,
    asksBeforeStart: true,
    coldAfterMinutes: 58,
    startedColdAfterMinutes: null,
    carries: true,
    goals: "native",
    goalBudget: true,
  };
  /** Antigravity CLI, which mints its own conversation's id, which Chord's
      hooks tell it in a terminal, and runs as a conversation over ACP. */
  const ANTIGRAVITY_CAPS: HarnessCaps = {
    resumable: true,
    titles: true,
    acp: true,
    integrated: true,
    mintsOwnId: true,
    turnSource: "hooks",
    heard: true,
    reportsMode: false,
    goesBack: false,
    filesBack: false,
    forks: true,
    forksAtMessage: false,
    forkCommand: "/fork",
    restartsOnGoingBack: false,
    goesOnAfterLimit: false,
    goesOnFromNotes: true,
    resumesAcrossAccounts: false,
    hasProfiles: false,
    listsModels: true,
    defaultModelOnly: false,
    knowsSubagents: false,
    subagentThreads: false,
    titleFromTerminal: false,
    commands: true,
    compactsWhenAsked: true,
    reviews: false,
    compactsAtFigure: false,
    offersStepTools: false,
    messageClosesQuestions: false,
    turnModels: true,
    sendNow: "steers",
    turnUsage: false,
    forgetsInstructions: false,
    keepsSubagentTools: false,
    drawsTurnBullets: false,
    terminalEffort: true,
    quitPresses: 0,
    asksBeforeStart: false,
    coldAfterMinutes: null,
    startedColdAfterMinutes: null,
    carries: true,
    goals: "chord",
    goalBudget: false,
  };

  /** A permission mode as the core describes it, kept under its own id. */
  const described = (
    id: string,
    label: string,
    standing: number,
    more: Partial<HarnessMode> = {},
  ): HarnessMode => ({
    id,
    label,
    description: null,
    standing,
    startable: true,
    kept: standing > 0 && standing < 5,
    asksFirst: false,
    storedAs: null,
    ...more,
  });

  /** The harnesses as the core describes them: Claude Code, Codex and
      Antigravity CLI, with their modes in the order their menus offer them.
      The window's own type knows two; the third's id is cast. */
  const HARNESSES: HarnessDescriptor[] = [
    {
      id: "claude-code",
      product: "Claude Code",
      name: "Claude",
      binary: "claude",
      dirVar: "CLAUDE_CONFIG_DIR",
      defaultDir: ".claude",
      trustScope: "This includes folders inside it.",
      setup: {
        command: "curl -fsSL https://claude.ai/install.sh | bash",
        link: "https://code.claude.com/docs/en/setup",
        oldest: null
      },
      signIn: {
        terminal: "claude auth login",
        browser: [
          "auth",
          "login"
        ],
        status: [
          "auth",
          "status"
        ],
        oneAtATime: false,
        hint: "Not signed in to {product} on this account. Sign in with /login in a session of it.",
        noPlan: "This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has {product} with no login; sign in with /login to see a plan's.",
        page: "a sign-in page",
        setupCommand: "claude",
        setupHint: "Run it once in a terminal and sign in."
      },
      models: [{"id": "fable", "label": "Fable", "tier": 0}, {"id": "opus", "label": "Opus", "tier": 1}, {"id": "sonnet", "label": "Sonnet", "tier": 2}, {"id": "haiku", "label": "Haiku", "tier": 3}],
      efforts: ["low", "medium", "high", "xhigh", "max"],
      modelListComplete: false,
      modelPrefix: "claude-",
      profiles: { noun: "", file: "", base: "" },
      agentAlias: true,
      goalCheck: "{product} checks at each stop",
      goalMetChecked: true,
      readsOnly: { by: "edits" },
      caps: CLAUDE_CODE_CAPS,
      modes: [
        described("default", "Default", 1, { asksFirst: true, description: "Asks before edits and commands" }),
        described("acceptEdits", "Accept edits", 2, { description: "Edits files, asks before commands" }),
        described("plan", "Plan", 0, { description: "Reads and plans, changes nothing" }),
        described("auto", "Auto", 4, { description: "Works alone, a classifier stops risky steps" }),
        described("dontAsk", "Don't ask", 1, { description: "Refuses what it would have asked about" }),
        described("bypassPermissions", "Bypass permissions", 5, { startable: false, description: "Runs anything without asking" }),
      ],
    },
    {
      id: "codex",
      product: "Codex",
      name: "Codex",
      binary: "codex",
      dirVar: "CODEX_HOME",
      defaultDir: ".codex",
      trustScope: "Trust in a repository root also applies to its folders and linked worktrees without their own record.",
      setup: {
        command: "npm install -g @openai/codex",
        link: "https://developers.openai.com/codex/cli",
        oldest: null
      },
      signIn: {
        terminal: "codex login",
        browser: [
          "login"
        ],
        status: [
          "login",
          "status"
        ],
        oneAtATime: true,
        hint: "This account is not signed in to {product}. Run {binary} login in a terminal and sign in.",
        noPlan: "This account has no plan limits to show. A login with an API key or a cloud provider has none, nor has {product} with no login; sign in with /login to see a plan's.",
        page: "a sign-in page",
        setupCommand: "codex",
        setupHint: "Run it once in a terminal and sign in."
      },
      models: [{"id": "default", "label": "Codex", "tier": null}],
      efforts: ["minimal", "low", "medium", "high", "xhigh"],
      modelListComplete: true,
      modelPrefix: "",
      profiles: { noun: "Codex profile", file: "{name}.config.toml", base: "config.toml" },
      agentAlias: true,
      goalCheck: "{product} checks its own work",
      goalMetChecked: false,
      readsOnly: { by: "sandbox" },
      caps: CODEX_CAPS,
      modes: [
        described("read-only", "Read only", 1, {
          asksFirst: true,
          description: "Reads files, and asks before it changes anything or runs a command that would",
        }),
        described("auto", "Auto", 3, {
          description: "Changes files and runs commands in the project, and asks you before going beyond it",
        }),
        described("auto-review", "Auto review", 4, {
          description: "Changes files and runs commands in the project, and Codex's reviewer decides what goes beyond it",
          storedAs: { mode: "auto", reviewer: "auto_review" },
        }),
        described("full-access", "Full access", 5, { description: "Changes anything and runs anything without asking" }),
      ],
    },
    {
      id: "antigravity" as HarnessId,
      product: "Antigravity CLI",
      name: "Antigravity",
      binary: "agy",
      dirVar: "",
      defaultDir: ".gemini",
      trustScope: "Trust in a project also applies to its worktrees.",
      setup: {
        command: null,
        link: "https://antigravity.google/docs/install?tab=cli",
        oldest: [
          1,
          5,
          20
        ]
      },
      signIn: {
        terminal: "agy",
        browser: [],
        status: [],
        oneAtATime: false,
        hint: "{product} is not signed in. Run {binary} in a terminal to sign in.",
        noPlan: "This account has no plan limits to show. A login with an API key or a cloud provider has none. Run {binary} in a terminal to sign in.",
        page: "a Google sign-in page",
        setupCommand: "agy",
        setupHint: "Run it once in a terminal and sign in."
      },
      models: [],
      efforts: [],
      modelListComplete: false,
      modelPrefix: "",
      profiles: { noun: "", file: "", base: "" },
      agentAlias: false,
      goalCheck: "",
      goalMetChecked: false,
      readsOnly: { by: "mode", mode: "plan" },
      caps: ANTIGRAVITY_CAPS,
      modes: [
        described("default", "Default", 1, { asksFirst: true, description: "Asks before edits and commands" }),
        described("accept-edits", "Accept edits", 2, { description: "Edits files, asks before commands" }),
        described("auto", "Auto", 4, { description: "Works in a sandbox, a review checks the rest" }),
        described("plan", "Plan", 0, { description: "Reads and plans, changes nothing" }),
      ],
    },
  ];
  /** A harness's menu of modes, as its sessions offer it when ready. */
  if (options.policies !== undefined) HARNESSES.push({
    ...HARNESSES[0], id: "opencode", name: "OpenCode", product: "OpenCode", binary: "opencode",
    requiresCompleteHistory: true,
    added: options.policies !== null, conversationPolicies: options.policies?.length ? options.policies : undefined,
    caps: { ...HARNESSES[0].caps, acp: true },
  });
  const preferences = new Map<string, import("../src/lib/coreTypes").Policy>();
  const menu = (harness: HarnessDescriptor) =>
    harness.modes
      .filter((mode) => mode.startable)
      .map((mode) => ({ value: mode.id, name: mode.label, description: mode.description }));
  const DESCRIBED = [...HARNESSES, ...(options.harnesses ?? [])];
  /** The description of a harness a start names; a start that names none
      the core describes runs as Claude Code. */
  const harnessOf = (agent: string) => DESCRIBED.find((harness) => harness.id === agent) ?? HARNESSES[0];
  const MODELS = [
    {
      value: "default",
      name: "Default (recommended)",
      description: "Sonnet, for everyday work",
      efforts: ["low", "medium", "high"],
    },
    { value: "haiku", name: "Haiku", description: null, efforts: [] as string[] },
    { value: "sonnet", name: "Sonnet", description: null, efforts: ["low", "medium", "high"] },
  ];
  /** What the agent says it runs on when no model was asked for. */
  const RESOLVED = "claude-sonnet-5-5";
  const command = (
    name: string,
    description: string,
    hint: string | null,
    source: string | null = null,
    skill = false,
  ): IntegratedCommand => ({ name, description, hint, skill, builtin: source === null, source });
  const COMMANDS = [
    command("compact", "Compact the conversation, keeping a summary", "[instructions]"),
    command("context", "Show what fills the context", null),
    command("init", "Write a CLAUDE.md for this project", null),
    command("review", "Review a pull request", "[pr]"),
    command("security-review", "Review the branch for security issues", null),
    command("release", "Bump, tag and push a release", "<version>", "project"),
    command("code-review", "Review the current diff for bugs", "[level]", "user", true),
    command("run", "Launch the app to see a change working", null, "project", true),
  ];
  /** Codex's own settings as the core tells them, for a session on
      `model` in `mode`: Fast on GPT-5-Codex alone, web search live under
      full access, and a search changed after the start applying from the
      next. */
  function codexSettings(own: AgentValues, model: string | null, mode: string | null, started: string): AgentSetting[] {
    const full = mode === "full-access";
    const runs = (search: string) => (full && (search === "cached" || search === "live") ? "live" : search);
    const speed = own.speed ?? "default";
    const fast = model === "gpt-5-codex";
    const choice = (value: string, name: string, description: string) => ({ value, name, description });
    const search = own.search ?? "cached";
    const searches = [
      choice("disabled", "Off", "Codex does not search."),
      choice("cached", "Cached", full ? "Live while the mode is Full access." : "OpenAI's index, no live fetch."),
      choice("indexed", "Indexed", "Live pages where the index allows."),
      choice("live", "Live", "Searches and reads the live web."),
    ];
    return [
      {
        key: "speed",
        name: "Speed",
        value: speed,
        default: "default",
        unchosen: "default",
        chosen: own.speed,
        choices: [
          choice("default", "Standard", "The usual speed and use of your plan."),
          choice("priority", "Fast", "2x speed, increased usage"),
        ],
        ...(speed !== "default" && !fast ? { held: `${model ?? "The model"} has no Fast` } : {}),
      },
      {
        key: "summary",
        name: "Summary",
        value: own.summary ?? "none",
        default: "none",
        unchosen: "none",
        chosen: own.summary,
        choices: [
          choice("auto", "Auto", "As much of its thinking as Codex finds useful."),
          choice("concise", "Concise", "A short summary of its thinking."),
          choice("detailed", "Detailed", "A fuller summary of its thinking."),
          choice("none", "None", "No thinking shown."),
        ],
      },
      {
        key: "search",
        name: "Web search",
        value: runs(search),
        default: runs("cached"),
        unchosen: "cached",
        chosen: own.search,
        choices: searches,
        ...(runs(search) !== runs(started) ? { later: `${searches.find((one) => one.value === runs(started))!.name} until the session's next start` } : {}),
      },
    ];
  }

  function ownSettings(session: Session): AgentSetting[] {
    return codexSettings(session.own, session.settings.model, session.settings.mode, session.ownStarted);
  }

  const CODEX_MODELS = [
    { value: "gpt-5-codex", name: "GPT-5-Codex", description: null, efforts: ["low", "medium", "high"] },
  ];
  /** The models Antigravity CLI lists in its config options, and its
      commands, which it runs when sent as a prompt that begins with one. */
  const ANTIGRAVITY_MODELS = [
    { value: "gemini-4-neon", name: "Gemini 4 Neon", description: null, efforts: ["low", "medium", "high", "xhigh"] },
    { value: "gemini-4-carbon", name: "Gemini 4 Carbon", description: null, efforts: ["low", "medium", "high"] },
  ];
  const ANTIGRAVITY_COMMANDS = [
    { ...command("goal", "Set a goal for the conversation", null), builtin: false },
    { ...command("compact", "Compact the conversation", null), builtin: false },
  ];
  /** Codex's commands that have a method of their own, then the skills
      it lists for the project. */
  const CODEX_COMMANDS = [
    command("compact", "Summarize the conversation to free context", null),
    command("rename", "Name the conversation", "<name>"),
    command("review", "Review code changes with Codex", "[instructions]"),
    command("release", "Cut a release", null, "project", true),
    command("skill-creator", "Make a skill", null, null, true),
  ];
  const UUID = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
  // Why the core says a conversation cannot go back.
  const NO_GOING_BACK = (product: string) => `${product} cannot go back through Chord`;
  const UNSAID = "That message is not in the conversation as the agent keeps it.";
  const COMPACTED =
    "The conversation was compacted after this message, so it cannot go back to before it.";
  const TAKEN_INTO =
    "Codex took this message into a turn that was running, which goes back with the message that began it.";
  const OLDER = "This conversation was kept by an older Codex and cannot go back. Run `codex migrate-rollouts --apply` in a terminal, then try again.";
  const NO_FILES = "Codex cannot put files back.";
  const UNSHOWN = "The files to put back changed since they were shown. Look at them again.";
  const TERMINAL_HELD =
    "This conversation went back to an earlier message, and a terminal would bring back what that left out. Send it a message in Chord first, or agree to bring that back.";
  const sessions = new Map<string, Session>();
  const lateMessages = new Map<string, Map<string, Extract<IntegratedEventBody, { type: "message" }>>>();
  const handlers = new Set<(event: IntegratedEvent) => void>();
  /** What takes the messages steered while `holdSteers` holds. */
  const steersHeld: (() => void)[] = [];
  /** Each conversation's transcript, by its id. */
  const transcripts = new Map<string, Written[]>();
  /** The configuration directory a transcript was written under, where a
      test named one. */
  const transcriptDirs = new Map<string, string>();
  /** The Claude Code conversations held at the point they went back to. */
  const heldConversations = new Set<string>();
  /** The conversations Codex keeps, the rest being Claude Code's. */
  const threads = new Set<string>();
  let historyHeld: { wait: Promise<void>; release: () => void } | null = null;
  let inside = false;
  /** What answers and replies tell, held until released. */
  let answersHeld: (() => void)[] | null = null;
  const told = (tell: () => void) => (answersHeld === null ? tell() : answersHeld.push(tell));
  /** The user's message the core sends for an answer to a request from
      before the restart, in place of answering the agent's call. */
  let restartedMessages = 0;
  const restartedSay = (id: string, text: string) => {
    const message = `restarted-${++restartedMessages}`;
    fake.calls.push({ method: "send", id, message, text, images: [] });
    told(() => fake.emit(id, { type: "message", message, state: "sent", error: null, text, images: [] }));
  };
  let count = 0;
  /** How deep in its own calls the fake is, and whether it is playing
      back what was kept across a reload. */
  let depth = 0;
  /** The time a call played back was first made at, while it plays. */
  let playedAt: number | null = null;
  /** The time now, or the time a call played back was first made at, so
      what it writes down is dated as it was. */
  const now = () => playedAt ?? Date.now();
  let replaying = false;
  /** Runs `then` after the call that asked for it, as the agent would;
      while calls are played back, what it did then is played back too. */
  const later = (then: () => void) => {
    if (!replaying) queueMicrotask(then);
  };
  let blocks = 0;
  let requests = 0;
  let calls = 0;
  let tasks = 0;

  const efforts = (model: string | null) =>
    [...MODELS, ...CODEX_MODELS, ...ANTIGRAVITY_MODELS].find(
      (entry) => entry.value === model || (model !== null && model.split(/[-_.]/).includes(entry.value)),
    )?.efforts ?? [];

  // Lengths are in UTF-8 bytes, and a cut falls on a character's edge.
  const size = (text: string) => new TextEncoder().encode(text).length;
  const cut = (text: string, keep: number) => {
    const bytes = new TextEncoder().encode(text);
    if (bytes.length <= keep) return { text, cut: false };
    let end = keep;
    while (end > 0 && (bytes[end] & 0xc0) === 0x80) end--;
    return { text: new TextDecoder().decode(bytes.slice(0, end)), cut: true };
  };
  /** Every string in a value cut down to `keep` bytes. */
  const cutStrings = (value: unknown, keep: number): { value: unknown; cut: boolean } => {
    if (typeof value === "string") {
      const done = cut(value, keep);
      return { value: done.text, cut: done.cut };
    }
    if (Array.isArray(value)) {
      const items = value.map((item) => cutStrings(item, keep));
      return { value: items.map((item) => item.value), cut: items.some((item) => item.cut) };
    }
    if (value !== null && typeof value === "object") {
      const fields = Object.entries(value).map(
        ([key, item]) => [key, cutStrings(item, keep)] as const,
      );
      return {
        value: Object.fromEntries(fields.map(([key, item]) => [key, item.value])),
        cut: fields.some(([, item]) => item.cut),
      };
    }
    return { value, cut: false };
  };
  /** A changed file cut down: its content, and its hunks past what the
      limit holds of their lines. */
  const cutChange = (change: IntegratedFileChange): IntegratedFileChange => {
    const content = change.content === null ? null : cut(change.content, CONTENT_KEEP);
    let room = CONTENT_KEEP;
    let keep = 0;
    for (const hunk of change.hunks) {
      const lines = hunk.lines.reduce((sum, line) => sum + size(line) + 1, 0);
      if (lines > room) break;
      room -= lines;
      keep += 1;
    }
    return {
      ...change,
      content: content?.text ?? null,
      hunks: change.hunks.slice(0, keep),
      truncated: change.truncated || !!content?.cut || keep < change.hunks.length,
    };
  };

  /** The sign-ins running, each ended by what it resolves with. */
  const signIns = new Map<string, (outcome: SignInOutcome) => void>();

  /** The folders a trust let one start go in, until it is made. */
  const passes = new Set<string>();

  const fake: FakeIntegrated = {
    harnesses: () => structuredClone(DESCRIBED),
    calls: [],
    events: [],
    untrusted: new Set(),
    trustTargets: new Map(),
    everyStart: new Set(),
    handed: [],
    holdReady: false,
    keepsBriefings: false,
    precautions: new Set(),
    compactRefusal: null,
    by: null,
    serverSignInPage: "https://linear.app/oauth/authorize?client_id=8f2c",
    serverSignInRefusal: null,
    forkRefusal: null,
    forked: new Map(),
    holdSteers: false,
    withdrawAnswer: null,

    start(startOptions, host) {
      const folder = startOptions.cwd ?? startOptions.project;
      if (fake.untrusted.has(folder))
        throw new Error(`untrusted: ${folder} has not been trusted in claude yet`);
      if (fake.everyStart.has(folder) && !passes.delete(folder))
        throw new Error(`untrusted: ${folder} holds files Chord did not write, which every chat reads`);
      if (startOptions.fork !== undefined) return forkOf(startOptions);
      if (startOptions.forked !== undefined && startOptions.session !== undefined) return forkedAgain(startOptions);
      const started = open(startOptions, host);
      fake.calls.push({ method: "start", options: startOptions, id: started.id });
      announce(started.id);
      if (fake.keepsBriefings && startOptions.briefing) started.briefing = { ...startOptions.briefing };
      return started;
    },

    signIn(signInOptions) {
      fake.calls.push({ method: "signIn", options: signInOptions });
      if (signIns.has(signInOptions.id)) return Promise.reject(new Error(`the sign-in ${signInOptions.id} is already running`));
      return new Promise((resolve) => signIns.set(signInOptions.id, resolve));
    },

    signInCancel(id) {
      fake.calls.push({ method: "signInCancel", id });
      return fake.signedIn(id, { outcome: "cancelled" });
    },

    signedIn(id, outcome = { outcome: "signedIn" }) {
      const key = id ?? [...signIns.keys()].at(-1);
      const end = key === undefined ? undefined : signIns.get(key);
      if (key === undefined || end === undefined) return false;
      signIns.delete(key);
      end(outcome);
      return true;
    },

    trust(trustOptions) {
      fake.calls.push({ method: "trust", options: trustOptions });
      const folder = trustOptions.cwd ?? trustOptions.project;
      if (fake.everyStart.has(folder)) passes.add(folder);
      else fake.untrusted.delete(folder);
    },

    send(id, message, text, images = [], answering = [], userRequest, sender) {
      const session = live(id);
      if (!text.trim() && images.length === 0) throw new Error("there is nothing to send");
      if (!UUID.test(message)) throw new Error(`"${message}" is not a UUID`);
      if (session.used.has(message)) throw new Error(`message ${message} was sent already`);
      session.used.add(message);
      fake.calls.push({
        method: "send", id, message, text, images,
        ...(answering.length ? { answering } : {}),
        ...(userRequest === undefined ? {} : { userRequest }),
      });
      const briefing = session.started.briefing;
      if (fake.keepsBriefings && briefing && !briefing.message && !text.startsWith("/")) {
        briefing.message = message;
        text = briefing.briefing + "\n\n" + text;
      }
      const queued = session.turn || session.pending.length > 0;
      session.pending.push(message);
      if (options.holding) {
        if (session.turn || session.handed !== null || session.held.length > 0)
          session.held.push({ message, text, images });
        else handOver(id, message);
      }
      const told: Told = {
        type: "message",
        ...(sender == null ? {} : {
          sender,
          author: sender.kind === "session" ? "session" as const : "chord" as const,
          settlesQuestion: false,
        }),
        message,
        state: queued ? "queued" : "sent",
        error: null,
        text,
        images,
      };
      session.told.set(message, told);
      fake.emit(id, told);
      // A message settles a question, or leaves a page offered to open
      // unopened, at once, or once it is steered into a turn that waits on
      // nothing else.
      const settles = (request: string) => {
        const asked = session.asked.get(request);
        return (
          asked?.kind === "question" ||
          (asked?.kind === "permission" && asked.event.type === "permissionAsked" && asked.event.page !== undefined)
        );
      };
      const steers =
        session.caps.messageClosesQuestions &&
        session.caps.sendNow === "steers" &&
        session.turn &&
        !session.compacting &&
        session.ran.size === 0 &&
        !session.recording &&
        session.asked.size > 0 &&
        [...session.asked.keys()].every((request) => answering.includes(request) && settles(request));
      const settle = () => {
        for (const request of answering)
          if (settles(request))
            fake.emit(id, {
              type: "answered",
              request,
              choice: session.asked.get(request)?.kind === "question" ? "allow" : "deny",
              answers: null,
              message: null,
              inChat: message,
            });
      };
      if (steers) {
        const steered = [...session.pending];
        later(() => {
          for (const taken of steered) fake.emit(id, { ...movedOn(taken, "taken"), error: null });
          settle();
        });
      } else if (!options.holding && session.caps.messageClosesQuestions && session.caps.sendNow !== "steers") settle();
    },

    interrupt(id) {
      const session = live(id);
      fake.calls.push({ method: "interrupt", id });
      if (!session.turn) {
        session.reporting = false;
        settle(id);
        return;
      }
      // The core answers first; the turn's end comes from the agent after.
      later(() => {
        for (const request of [...session.asked.keys()])
          fake.emit(id, { type: "withdrawn", request });
        if (session.turn) fake.endTurn(id, "interrupted");
      });
    },

    sendNow(id) {
      const session = live(id);
      const why =
        session.pending.length === 0
          ? "no message waits"
          : session.asked.size > 0
            ? "the agent waits for an answer first"
            : session.compacting
              ? "the conversation is being compacted"
              : !session.turn
                ? "no turn runs, and the agent takes the message next"
                : null;
      if (why !== null) throw new Error(why);
      fake.calls.push({ method: "sendNow", id });
      if (options.holding || session.caps.sendNow === "steers") {
        // Steered into the running turn, in the order sent, and taken once
        // the agent answers.
        const steered = options.holding ? session.held.splice(0).map((held) => held.message) : [...session.pending];
        const take = () => {
          for (const message of steered) fake.emit(id, { ...movedOn(message, "taken"), error: null });
        };
        if (fake.holdSteers) steersHeld.push(take);
        else later(take);
        return { sendNow: "delivering" };
      }
      // Interrupted, and the agent takes every waiting message at once.
      later(() => {
        if (session.turn) fake.endTurn(id, "interrupted");
        fake.emit(id, { type: "turnStarted", messages: [...session.pending] });
      });
      return { sendNow: "stopped" };
    },

    releaseSteers() {
      for (const take of steersHeld.splice(0)) take();
    },

    withdraw(id, message) {
      const session = live(id);
      const ran = session.ran.get(message);
      if (ran !== undefined) {
        if (ran.state !== "queued") throw new Error("the command runs already");
        fake.calls.push({ method: "withdraw", id, message });
        fake.emit(id, { ...ran, state: "withdrawn" });
        return;
      }
      if (!session.pending.includes(message) || session.handed === message)
        throw new Error("the agent has taken the message already");
      fake.calls.push({ method: "withdraw", id, message });
      fake.emit(id, { ...movedOn(message, "withdrawn"), error: null });
      if (fake.withdrawAnswer !== null) throw new Error(fake.withdrawAnswer);
    },

    run(id, command, text, offered = false) {
      const session = live(id);
      if (!text.trim()) throw new Error("there is no command to run");
      if (!UUID.test(command)) throw new Error(`"${command}" is not a UUID`);
      if (session.used.has(command)) throw new Error(`command ${command} was sent already`);
      session.used.add(command);
      fake.calls.push({ method: "run", id, command, text, offered });
      fake.emit(id, {
        type: "command",
        command,
        state: commandWaits(session) ? "queued" : "running",
        text,
        exitCode: null,
        output: null,
        truncated: false,
        error: null,
      });
    },

    stopCommand(id, command) {
      const session = live(id);
      if (session.ran.get(command)?.state !== "running") throw new Error("that command is not running");
      fake.calls.push({ method: "stopCommand", id, command });
      later(() => fake.finishCommand(id, command, { state: "stopped", exitCode: null }));
    },

    commandOutput(id, command, delta) {
      fake.emit(id, { type: "commandOutput", command, delta });
    },

    finishCommand(id, command, finishOptions = {}) {
      const ran = sessions.get(id)?.ran.get(command);
      if (ran?.state !== "running") throw new Error("that command is not running");
      const state = finishOptions.state ?? "done";
      const session = sessions.get(id)!;
      if (
        session.agent === "codex" &&
        fake.calls.some((call) => call.method === "run" && call.command === command && call.offered)
      )
        session.recording = true;
      fake.emit(id, {
        ...ran,
        state,
        exitCode: finishOptions.exitCode !== undefined ? finishOptions.exitCode : state === "done" ? 0 : null,
        output: finishOptions.output ?? ran.output ?? "",
        truncated: finishOptions.truncated ?? false,
        error: finishOptions.error ?? (state === "failed" ? "the command could not run" : null),
      });
    },

    compact(id, instructions) {
      const session = live(id);
      const words = instructions?.trim() ? instructions.trim() : null;
      if (!session.caps.compactsWhenAsked)
        throw new Error(`Chord does not ask ${harnessOf(session.agent).product} to compact yet`);
      if (session.agent !== "claude-code" && words !== null)
        throw new Error(`${harnessOf(session.agent).product} compacts without instructions`);
      if (fake.compactRefusal !== null) throw new Error(fake.compactRefusal);
      fake.calls.push({ method: "compact", id, instructions: words });
      session.compactAsked = true;
      // The agent takes it once no turn runs, after the call answers.
      later(() => {
        if (!session.turn) compactNow(id);
      });
    },

    review(id, target) {
      const session = live(id);
      if (!session.caps.reviews)
        throw new Error(`Chord does not ask ${harnessOf(session.agent).product} to review`);
      if (session.turn) throw new Error("a turn runs");
      fake.calls.push({ method: "review", id, target });
      const said =
        target.type === "uncommittedChanges"
          ? "uncommitted changes"
          : target.type === "baseBranch"
            ? `changes against '${target.branch}'`
            : target.type === "commit"
              ? `commit ${target.sha.slice(0, 7)}${target.title ? `: ${target.title}` : ""}`
              : target.instructions;
      fake.emit(id, { type: "turnStarted", messages: [] });
      later(() => fake.emit(id, { type: "reviewStarted", target: said }));
    },

    serverSignIn(id, server) {
      live(id);
      fake.calls.push({ method: "serverSignIn", id, server });
      if (fake.serverSignInRefusal !== null) {
        fake.emit(id, { type: "mcpSignIn", server, state: "failed", error: fake.serverSignInRefusal });
        throw new Error(fake.serverSignInRefusal);
      }
      fake.emit(id, { type: "mcpSignIn", server, state: "signingIn" });
      return fake.serverSignInPage;
    },

    answer(id, request, choice, message, mark) {
      const session = live(id);
      const asked = session.asked.get(request);
      if (asked?.kind !== "permission")
        throw new Error("the agent is not waiting on that request");
      if (mark !== undefined && asked.event.mark !== mark)
        throw new Error("the agent is not waiting on that request any more");
      const offer = asked.offers.find((offer) => offer.choice === choice);
      if (!offer) throw new Error("that choice was not offered for this request");
      const said = offer.message && message?.trim() ? message.trim() : null;
      fake.calls.push({ method: "answer", id, request, choice, message: said, ...(mark === undefined ? {} : { mark }) });
      // A request from before the restart is answered by the user's
      // message to the agent, as the core sends it.
      if (asked.event.beforeRestart) {
        const allows = choice !== "deny";
        restartedSay(id, `Chord restarted while your request to use ${asked.event.type === "permissionAsked" ? asked.event.tool : ""} waited for my answer, so the call did not run. ${allows ? "I allow it. Make the same call again." : "I do not allow it."}`);
        told(() => fake.emit(id, { type: "answered", request, choice, answers: null, message: allows ? null : said }));
        return;
      }
      told(() => {
        fake.emit(id, { type: "answered", request, choice, answers: null, message: said });
        // Cancelling stops the turn, which the agent then ends.
        if (choice === "cancel")
          later(() => {
            if (session.turn) fake.endTurn(id, "interrupted");
          });
      });
    },

    reply(id, request, answers, mark) {
      const session = live(id);
      const asked = session.asked.get(request);
      if (asked?.kind !== "question")
        throw new Error("the agent is not waiting on that question");
      if (mark !== undefined && asked.event.mark !== mark)
        throw new Error("the agent is not waiting on that request any more");
      if (answers) {
        if (answers.length !== asked.questions.length)
          throw new Error(`${answers.length} answers for ${asked.questions.length} questions`);
        if (answers.some((answer, at) => !asked.questions[at].optional && !answer.some((part) => part.trim())))
          throw new Error("a question has no answer");
        asked.questions.forEach((question, at) => {
          if (question.other) return;
          const labels = question.options.map((option) => option.label);
          const own = answers[at].map((part) => part.trim()).find(
            (part) => part && !labels.includes(part),
          );
          if (own !== undefined)
            throw new Error(`"${own}" is not one of the options of "${question.question}"`);
        });
      }
      fake.calls.push({ method: "reply", id, request, answers, ...(mark === undefined ? {} : { mark }) });
      if (asked.event.beforeRestart && answers !== null) {
        const said = asked.questions.map((question, at) => `${question.question}\n${answers[at].join(", ")}`);
        restartedSay(id, ["Chord restarted while your question waited for my answer, so it was cut off. My answers:", ...said].join("\n\n"));
      }
      // No window is told a secret question's answer.
      told(() =>
        fake.emit(id, {
          type: "answered",
          request,
          choice: answers ? "allow" : "deny",
          answers:
            answers?.map((answer, at) => (asked.questions[at]?.secret ? null : answer)) ?? null,
          message: null,
        }),
      );
    },

    configure(id, settings) {
      const session = live(id);
      fake.calls.push({ method: "configure", id, settings });
      if (settings.policy && session.settings.policy) {
        const previous = session.settings.policy;
        const selected = settings.policy;
        const effective = previous.readsOnly ? "plan" : selected;
        if (previous.parentStanding === null && effective !== "plan") preferences.set(session.agent, effective);
        fake.emit(id, { type: "conversationPolicy", policy: { ...previous, selected, effective } });
      }
      const before = session.settings;
      const next = {
        model: settings.model ?? session.settings.model,
        mode: settings.mode ?? session.settings.mode,
        effort: settings.effort ?? session.settings.effort,
      };
      if (
        next.model !== session.settings.model ||
        next.mode !== session.settings.mode ||
        next.effort !== session.settings.effort
      )
        fake.emit(id, { type: "configured", ...next, efforts: efforts(next.model) });
      if (settings.readsOnly !== undefined) fake.precautions.delete(id);
      if (settings.readsOnly !== undefined && settings.readsOnly !== session.readsOnly)
        fake.emit(id, { type: "readsOnly", on: settings.readsOnly });
      const agent = settings.agent ?? {};
      if (Object.keys(agent).length > 0) {
        if (session.agent !== "codex") throw new Error(`${session.agent} has no setting ${Object.keys(agent)[0]}`);
        session.own = { ...session.own, ...agent };
      }
      if (session.agent === "codex" && (Object.keys(agent).length > 0 || next.model !== before.model || next.mode !== before.mode))
        fake.emit(id, { type: "agentSettings", settings: ownSettings(session) });
      return { ...session.settings, readsOnly: session.readsOnly, agent: chosenValues(session) };
    },

    holds(id) {
      return sessions.has(id);
    },

    snapshot(id) {
      const session = live(id);
      fake.calls.push({ method: "snapshot", id });
      return {
        state: (session.state as IntegratedSnapshot["state"] | null) ?? "idle",
        turn: session.turn,
        settings: { ...session.settings, readsOnly: session.readsOnly, agent: chosenValues(session) },
        efforts: [...session.efforts],
        ...(session.agent === "codex" && session.ready !== null ? { agentSettings: ownSettings(session) } : {}),
        ready: session.ready,
        requests: [...session.asked.values()].map((asked) => asked.event),
        messages: [...lateMessages.get(id)?.values() ?? [], ...session.pending.flatMap((message) => {
          const told = session.told.get(message);
          return told ? [told] : [];
        })],
        limits: session.limits,
        resumedAt: session.resumedAt,
        tasks: [...session.starts.values()],
        commands: [...session.ran.values()].map((ran) => ({ ...ran })),
        ...(fake.keepsBriefings ? { briefing: session.started.briefing } : {}),
        ...compactionOf(session.started),
        ...(fake.precautions.has(id) ? { precaution: true } : {}),
        ...(options.unmarked ? {} : { seq: session.seq }),
      };
    },

    async history(historyOptions) {
      fake.calls.push({ method: "history", options: historyOptions });
      const codex = historyOptions.agent === "codex";
      const own = threads.has(historyOptions.session) === codex;
      // Read when asked; a held read only answers late.
      const items = JSON.parse(JSON.stringify(own ? (transcripts.get(historyOptions.session) ?? []) : [])) as Written[];
      const dir = transcriptDirs.get(historyOptions.session);
      const kept = transcripts.has(historyOptions.session) && (dir === undefined || dir === historyOptions.configDir);
      if (historyHeld !== null) await historyHeld.wait;
      if (codex && !own) throw new Error("Codex does not have this conversation");
      if (!codex && !kept)
        throw new Error(`Claude Code has no transcript of it in ${historyOptions.configDir ?? "~/.claude"}`);
      if (historyOptions.imagesApart === true && !inside)
        for (const item of items)
          if (item.event.type === "message")
            for (const [at, image] of item.event.images.entries())
              if (image.data !== "") Object.assign(image, { data: "", ref: `${item.event.message}/${at}` });
      return { items, cut: false };
    },

    async historyImages(of, refs) {
      fake.calls.push({ method: "historyImages", of, refs });
      if (!transcripts.has(of.session))
        throw new Error(`Claude Code has no transcript of it in ${of.configDir ?? "~/.claude"}`);
      const items = transcripts.get(of.session) ?? [];
      return refs.map((ref) => {
        const cut = ref.lastIndexOf("/");
        const [message, at] = [ref.slice(0, cut), Number(ref.slice(cut + 1))];
        for (const item of items)
          if (item.event.type === "message" && item.event.message === message && item.event.images.length > 0) {
            const image = item.event.images[at];
            return image === undefined || image.data === "" ? null : { mediaType: image.mediaType, data: image.data };
          }
        return null;
      });
    },

    imagesInside() {
      inside = true;
    },

    transcript(session, items, agent = "claude-code", configDir) {
      if (agent === "codex") threads.add(session);
      if (configDir !== undefined) transcriptDirs.set(session, configDir);
      transcripts.set(session, [...items, ...(transcripts.get(session) ?? [])]);
    },

    holdAnswers() {
      answersHeld ??= [];
    },

    releaseAnswers() {
      const held = answersHeld ?? [];
      answersHeld = null;
      for (const tell of held) tell();
    },

    holdHistory() {
      if (historyHeld !== null) return;
      let release = () => {};
      const wait = new Promise<void>((resolve) => (release = resolve));
      historyHeld = { wait, release };
    },

    releaseHistory() {
      const held = historyHeld;
      historyHeld = null;
      held?.release();
    },

    files: new Map(),
    older: new Set(),
    rewindFallback: null,
    rewindFails: null,

    rewindPoints(id) {
      const session = live(id);
      fake.calls.push({ method: "rewindPoints", id });
      if (!session.caps.goesBack) return { points: [], why: null };
      return pointsOf(session);
    },

    rewindPreview(id, message) {
      const session = live(id);
      fake.calls.push({ method: "rewindPreview", id, message });
      if (!session.caps.filesBack) throw new Error(NO_FILES);
      const preview = fake.files.get(message);
      if (!preview) throw new Error("No file checkpoint found for this message.");
      return { ...preview, files: [...preview.files] };
    },

    rewind(id, message, what) {
      const session = live(id);
      if (!session.caps.goesBack) throw new Error(NO_GOING_BACK(harnessOf(session.agent).product));
      const why = unrested(session);
      if (why !== null) throw new Error(why);
      if (!what.conversation && what.files === null)
        throw new Error("neither the conversation nor the files were asked to go back");
      const conversation = conversationOf(session)!;
      if (!session.caps.filesBack && what.files !== null) throw new Error(NO_FILES);
      const points = pointsOf(session);
      if (points.why !== null) throw new Error(points.why);
      const point = points.points.find((point) => point.message === message);
      if (!point) throw new Error(UNSAID);
      if (what.files !== null && !point.files)
        throw new Error("Claude Code kept no files from before this message.");
      if (what.conversation && !point.conversation) throw new Error(point.why ?? UNSAID);
      const shown = what.files;
      if (shown !== null && (fake.files.get(message)?.files ?? []).some((file) => !shown.includes(file)))
        throw new Error(UNSHOWN);
      fake.calls.push({
        method: "rewind",
        id,
        message,
        conversation: what.conversation,
        files: what.files,
      });
      const files = what.files !== null ? [...(fake.files.get(message)?.files ?? [])] : [];
      const rewound = (on: string, back: boolean) =>
        fake.emit(on, { type: "rewound", message, conversation: back, files });
      if (!what.conversation || !session.caps.restartsOnGoingBack) {
        if (what.conversation) cutAt(conversation, message);
        rewound(id, what.conversation);
        return { id, sessionId: conversation, files, fallback: null, error: null };
      }
      // Claude Code starts again, the session it goes back from ending
      // first: from the entry before the message, or for the first as a
      // new conversation, or whole where it does not come up from there.
      if (fake.rewindFails !== null) {
        fake.end(id, true);
        return { id: null, sessionId: null, files, fallback: null, error: fake.rewindFails };
      }
      const fallback = fake.rewindFallback;
      const first = points.points[0]?.message === message;
      const whole = fallback === null && !first ? cutAt(conversation, message) : null;
      const next = again(id, session, fallback === null && first ? undefined : conversation);
      if (fallback === null) rewound(next.id, true);
      else if (files.length > 0) rewound(next.id, false);
      if (fallback === null && files.length === 0)
        sessions.get(next.id)!.undo = { conversation, transcript: whole };
      if (fallback === null && !first) heldConversations.add(conversation);
      else heldConversations.delete(conversation);
      return { id: next.id, sessionId: next.sessionId, files, fallback, error: null };
    },

    rewindUndo(id) {
      const session = live(id);
      if (session.undo === null) throw new Error("there is no going back to undo in this session");
      const why = unrested(session);
      if (why !== null) throw new Error(why);
      if (session.turned || session.used.size > 0)
        throw new Error("the conversation has gone on since it went back");
      fake.calls.push({ method: "rewindUndo", id });
      const { conversation, transcript } = session.undo;
      if (transcript !== null) transcripts.set(conversation, transcript);
      heldConversations.delete(conversation);
      const next = again(id, session, conversation);
      return { id: next.id, sessionId: next.sessionId, files: [], fallback: null, error: null };
    },

    held(heldOptions) {
      fake.calls.push({ method: "held", options: heldOptions });
      return heldOptions.agent === "claude-code" && heldConversations.has(heldOptions.session);
    },

    terminalResume(session, bringBack) {
      if (!heldConversations.has(session)) return;
      if (!bringBack) throw new Error(`held: ${TERMINAL_HELD}`);
      heldConversations.delete(session);
    },

    stop(id) {
      live(id);
      fake.calls.push({ method: "stop", id });
      later(() => fake.end(id, true));
    },

    subscribe(handler) {
      handlers.add(handler);
      return () => handlers.delete(handler);
    },

    replay(id, events) {
      for (const body of events) {
        const event = { ...body, id } as IntegratedEvent;
        fake.events.push(event);
        for (const handler of handlers) handler(event);
      }
    },

    ready(id) {
      const session = live(id);
      const ready = session.heldReady;
      if (ready === null) throw new Error("the agent said it was ready already");
      session.heldReady = null;
      fake.emit(id, ready);
    },

    commands(id, commands) {
      fake.emit(id, { type: "commands", commands });
    },

    emit(id, body) {
      const session = sessions.get(id);
      if (!session || session.ended) return;
      const told = new Map(session.told);
      switch (body.type) {
        case "ready":
        case "configured":
          session.settings = { ...session.settings, model: body.model, mode: body.mode, effort: body.effort };
          session.efforts = body.efforts;
          if (body.type === "ready") session.ready = body;
          break;
        case "conversationPolicy":
          session.settings.policy = body.policy;
          break;
        case "readsOnly":
          session.readsOnly = body.on;
          break;
        case "commands":
          if (session.ready !== null) session.ready = { ...session.ready, commands: body.commands };
          break;
        case "turnStarted": {
          session.recording = false;
          const messages = body.messages.filter((m) => session.pending.includes(m) || lateMessages.get(id)?.has(m));
          for (const message of messages) {
            const late = lateMessages.get(id)?.get(message);
            if (late !== undefined) fake.emit(id, { ...late, state: "taken", error: null });
          }
          if (session.turn) {
            for (const message of messages)
              fake.emit(id, { ...movedOn(message, "taken"), error: null });
            return;
          }
          session.turn = true;
          session.turned = true;
          session.reporting = false;
          session.pending = session.pending.filter((m) => !messages.includes(m));
          for (const message of messages) session.told.delete(message);
          body = { type: "turnStarted", messages };
          break;
        }
        case "message": {
          const message = body.message;
          if (body.state === "taken" || body.state === "dropped" || body.state === "withdrawn") {
            const late = lateMessages.get(id)?.get(message);
            if (!session.pending.includes(message) && late === undefined) return;
            if (body.state === "dropped" && body.error === "Not confirmed by the agent. It may still arrive.") {
              const known = session.told.get(message);
              const messages = lateMessages.get(id) ?? new Map();
              messages.set(message, { ...known, ...body, text: known?.text ?? body.text, images: known?.images ?? body.images });
              lateMessages.set(id, messages);
            } else if (body.state === "taken" && late !== undefined) {
              body = { ...late, state: "taken", error: null };
              lateMessages.get(id)!.set(message, body);
            }
            session.pending = session.pending.filter((m) => m !== message);
            session.told.delete(message);
            session.held = session.held.filter((held) => held.message !== message);
          }
          break;
        }
        case "text":
        case "thinking":
        case "toolStarted":
          if (body.parent === null && !session.turn)
            fake.emit(id, { type: "turnStarted", messages: [] });
          if (body.type === "toolStarted") session.open.set(body.call, body.parent);
          break;
        case "toolInput":
        case "toolOutput": {
          const delta = body.delta;
          if (delta !== null) {
            const streamed = (session.streamed.get(body.call) ?? 0) + size(delta);
            session.streamed.set(body.call, streamed);
            if (streamed > CONTENT_KEEP) return;
          } else if (body.type === "toolInput" && body.input !== null && body.input !== undefined) {
            const input = cutStrings(body.input, OUTPUT_KEEP);
            body = { ...body, input: input.value, truncated: body.truncated || input.cut };
          }
          break;
        }
        case "toolFinished": {
          session.open.delete(body.call);
          session.streamed.delete(body.call);
          const output = cut(body.output, OUTPUT_KEEP);
          const changes = body.changes.map(cutChange);
          body = { ...body, output: output.text, truncated: body.truncated || output.cut, changes };
          break;
        }
        case "turnDiff": {
          const diff = cut(body.diff, CONTENT_KEEP);
          body = { ...body, diff: diff.text, truncated: body.truncated || diff.cut };
          break;
        }
        case "turnEnded": {
          if (!session.turn) fake.emit(id, { type: "turnStarted", messages: [] });
          // Codex withdraws what the turn asked when it ends, with no answer.
          if (session.agent === "codex")
            for (const request of [...session.asked.keys()]) fake.emit(id, { type: "withdrawn", request });
          const working = new Set(session.subagents.values());
          close(id, (parent) => parent === null || !working.has(parent));
          session.turn = false;
          session.reporting = false;
          session.compacting = false;
          break;
        }
        case "permissionAsked": {
          const input = cutStrings(body.input, OUTPUT_KEEP);
          body = { ...body, input: input.value, truncated: body.truncated || input.cut };
          session.asked.set(body.request, { kind: "permission", offers: body.choices, event: body });
          break;
        }
        case "questionAsked":
          session.asked.set(body.request, {
            kind: "question",
            questions: body.questions,
            event: body,
          });
          break;
        case "answered":
        case "withdrawn":
          session.asked.delete(body.request);
          break;
        case "taskStarted":
          session.tasks.set(body.task, {
            call: body.call,
            kind: body.kind,
            background: body.background,
            ambient: body.ambient,
          });
          session.starts.set(body.task, body);
          if (body.kind === "agent" && !body.ambient) session.subagents.set(body.task, body.call);
          break;
        case "taskFinished":
          session.tasks.delete(body.task);
          session.starts.delete(body.task);
          if (body.reports && !session.turn && body.status !== "lost") session.reporting = true;
          if (session.subagents.has(body.task)) {
            const call = session.subagents.get(body.task) ?? null;
            session.subagents.delete(body.task);
            if (call !== null) close(id, (parent) => parent === call);
          }
          break;
        case "compacting":
          session.compacting = true;
          break;
        case "compacted":
        case "compactFailed":
          session.compacting = false;
          break;
        case "limits":
          session.limits = body;
          break;
        case "command":
          if (body.state === "queued" || body.state === "running") session.ran.set(body.command, body);
          else if (!session.ran.delete(body.command)) return;
          break;
        case "commandOutput": {
          const ran = session.ran.get(body.command);
          if (ran?.state !== "running") return;
          session.ran.set(body.command, { ...ran, output: (ran.output ?? "") + body.delta });
          break;
        }
        case "ended":
          session.ended = true;
          break;
      }
      const named =
        fake.by !== null &&
        (body.type === "answered" ||
          body.type === "ended" ||
          (body.type === "message" && (body.text !== null || body.state === "withdrawn")))
          ? { ...body, by: fake.by }
          : body;
      remember(session, named, told);
      const event = { ...named, id, ...numbered(session) } as IntegratedEvent;
      fake.events.push(event);
      for (const handler of handlers) handler(event);
      // A session started reading only says so right after it is ready.
      if (body.type === "ready" && session.readsOnly) fake.emit(id, { type: "readsOnly", on: true });
      if (body.type === "turnEnded") afterTurn(id);
      if (body.type === "turnEnded" || (body.type === "command" && body.state !== "queued"))
        nextCommand(id);
      if (body.type !== "state" && body.type !== "ended") {
        release(id);
        settle(id);
      }
    },

    startTurn(id, messages) {
      const session = live(id);
      const waiting = options.holding
        ? session.handed === null
          ? []
          : [session.handed]
        : [...session.pending];
      fake.emit(id, { type: "turnStarted", messages: messages ?? waiting });
    },

    endTurn(id, outcome = "done", error, output = 1) {
      fake.emit(id, {
        type: "turnEnded",
        outcome,
        error: outcome === "failed" ? (error ?? "the turn failed") : null,
        totalCostUsd: 0.001,
        durationMs: 10,
        usage: { inputTokens: 3, cachedTokens: 2, outputTokens: output, reasoningTokens: 0 },
      });
    },

    turn(id, text, turnOptions = {}) {
      const parent = turnOptions.parent ?? null;
      if (parent === null) fake.startTurn(id, turnOptions.messages);
      streamed(id, "text", text, parent, turnOptions.pieces ?? 3);
      if (parent === null) fake.endTurn(id, "done", undefined, turnOptions.output);
    },

    think(id, text, thinkOptions = {}) {
      streamed(id, "thinking", text, thinkOptions.parent ?? null, 2);
    },

    ask(id, tool, input, askOptions = {}) {
      const session = live(id);
      const mode = session.settings.policy?.effective;
      if (mode && askOptions.held && askOptions.call) {
        const modeLabel = harnessOf(session.agent).conversationPolicies!.find(m => m.id === mode)!.label;
        fake.emit(id, { type: "permissionDecision", call: askOptions.call, modeLabel,
          decision: { mode, outcome: "refused", rule: "gate", targets: [], elapsedMs: 1 } });
        fake.notice(id, "Handing over is held: " + askOptions.held, "warning");
        return "";
      }
      // A request put back after a restart goes by an id of its own.
      const request = `${askOptions.beforeRestart ? "restored:" : ""}request-${++requests}`;
      const choices: PermissionOffer[] = [{ choice: "allow", remembers: null, message: false }];
      if (askOptions.session)
        choices.push({ choice: "allowSession", remembers: askOptions.session, message: false });
      if (askOptions.always)
        choices.push({ choice: "allowAlways", remembers: askOptions.always, message: false });
      choices.push({ choice: "deny", remembers: null, message: true });
      if (!askOptions.beforeRestart) choices.push({ choice: "cancel", remembers: null, message: true });
      fake.emit(id, {
        type: "permissionAsked",
        request,
        call: askOptions.call ?? null,
        parent: null,
        tool,
        ...(askOptions.requested === undefined ? {} : { requested: askOptions.requested }),
        input,
        truncated: false,
        description: null,
        path: askOptions.path ?? null,
        readsOnly: askOptions.readsOnly ?? false,
        choices,
        ...(askOptions.beforeRestart ? { beforeRestart: true } : {}),
      });
      return request;
    },

    question(id, asking, parent = null, beforeRestart = false) {
      const request = `${beforeRestart ? "restored:" : ""}request-${++requests}`;
      const questions = asking.map((question) => ({ secret: false, other: true, ...question }));
      fake.emit(id, {
        type: "questionAsked",
        request,
        call: null,
        parent,
        questions,
        ...(beforeRestart ? { beforeRestart: true } : {}),
      });
      return request;
    },

    startTool(id, name, input, toolOptions = {}) {
      const call = `call-${++calls}`;
      const parent = toolOptions.parent ?? null;
      fake.emit(id, { type: "toolStarted", call, parent, name, kind: toolOptions.kind ?? "other" });
      fake.emit(id, { type: "toolInput", call, parent, delta: null, input, truncated: false });
      return call;
    },

    finishTool(id, call, output, finishOptions = {}) {
      const parent = sessions.get(id)?.open.get(call) ?? null;
      fake.emit(id, {
        type: "toolFinished",
        call,
        parent,
        output,
        error: finishOptions.error ?? false,
        truncated: false,
        changes: finishOptions.changes ?? [],
      });
    },

    tool(id, name, input, output, toolOptions = {}) {
      const call = fake.startTool(id, name, input, toolOptions);
      fake.finishTool(id, call, output, { changes: toolOptions.changes });
      return call;
    },

    task(id, call, taskOptions = {}) {
      tasks += 1;
      const task = taskOptions.task ?? `task-${tasks}`;
      fake.emit(id, {
        type: "taskStarted",
        task,
        call,
        kind: taskOptions.kind ?? "agent",
        description: taskOptions.description ?? null,
        prompt: taskOptions.prompt ?? null,
        background: taskOptions.background ?? true,
        ambient: taskOptions.ambient ?? false,
        role: taskOptions.role ?? null,
        nickname: taskOptions.nickname ?? null,
        thread: taskOptions.thread ?? taskOptions.task ?? null,
      });
      return task;
    },

    finishTask(id, task, status = "completed", summary, finishOptions = {}) {
      const known = sessions.get(id)?.tasks.get(task);
      const reports =
        finishOptions.reports ??
        (known?.kind === "agent" && known.background && !known.ambient && status !== "lost");
      fake.emit(id, {
        type: "taskFinished",
        task,
        call: known?.call ?? null,
        status,
        summary: summary ?? null,
        reports,
      });
    },

    plan(id, steps, text = null) {
      fake.emit(id, { type: "plan", call: null, parent: null, text, steps });
    },

    compaction(id, reason = "full") {
      fake.emit(id, { type: "compacting" });
      fake.emit(id, { type: "compacted", reason, tokensBefore: 100, tokensAfter: 10 });
    },

    context(id, used, size) {
      fake.emit(id, { type: "context", used, size });
    },

    limits(id, windows, limitOptions = {}) {
      const session = live(id);
      const takenAt = limitOptions.takenAt ?? Math.floor(Date.now() / 1000);
      fake.emit(id, {
        type: "limits",
        agent: session.agent as HarnessId,
        plan: limitOptions.plan ?? null,
        windows: windows.map((window) => ({
          model: null,
          resetsAt: null,
          severity: null,
          ...window,
        })),
        readAt: limitOptions.readAt === undefined ? takenAt : limitOptions.readAt,
        takenAt,
      });
    },

    notice(id, message, level = "info") {
      fake.emit(id, { type: "notice", level, message });
    },

    expire(id, request) {
      fake.emit(id, { type: "withdrawn", request });
    },

    drop(id, message, error = "the agent refused the message") {
      fake.emit(id, { ...movedOn(message, "dropped"), error });
    },

    skip(id, pieces) {
      fake.emit(id, { type: "skipped", pieces });
    },

    end(id, clean = true) {
      const session = sessions.get(id);
      if (!session || session.ended) return;
      // What is open closes without a state of its own, as in the core.
      session.state = "closing";
      close(id, () => true);
      if (session.turn) {
        session.turn = false;
        say(id, {
          type: "turnEnded",
          outcome: "failed",
          error: "the agent ended during the turn",
          totalCostUsd: null,
          durationMs: null,
          usage: null,
        });
      }
      for (const request of [...session.asked.keys()]) say(id, { type: "withdrawn", request });
      for (const message of session.pending)
        say(id, {
          ...movedOn(message, "dropped"),
          error: "the agent ended before it took the message",
        });
      for (const ran of session.ran.values())
        say(id, {
          ...ran,
          state: "dropped",
          output: ran.output ?? "",
          error: ran.state === "running" ? "the session ended while it ran" : "the session ended before it ran",
        });
      if (!clean)
        say(id, { type: "error", kind: "process", message: "claude ended with code 1" });
      fake.emit(id, { type: "ended", code: clean ? 0 : 1, clean });
      sessions.delete(id);
    },
  };

  type FakeTeam = { build?: string; lead?: { models?: { harness: string; model: string }[] } };

  /** The team of that name, as the page's fake core gives its teams. */
  function teamNamed(name: string): FakeTeam | undefined {
    return (globalThis as { __teamOf?: (name: string) => FakeTeam | undefined }).__teamOf?.(name);
  }

  /** The model a lead's first start with its team begins on, as the core
      gives it: the team's first lead model for the harness, where the
      start names none or only the one last chosen. */
  function teamsModel(startOptions: IntegratedStartOptions, harness: string): string | undefined {
    if (startOptions.team === undefined || startOptions.again === true || startOptions.session !== undefined) return;
    if (startOptions.model !== undefined && startOptions.lastChosen?.model !== true) return;
    return teamNamed(startOptions.team)?.lead?.models?.find((model) => model.harness === harness)?.model;
  }

  /** Whether the team of that name names a builder (so the lead only
      reads), as the page's fake core gives its teams; a team it does not
      know reads only. */
  function leadOnlyReads(name: string): boolean {
    const team = teamNamed(name);
    if (team === undefined) return true;
    return typeof team.build === "string" && team.build.trim() !== "";
  }

  /** Makes a session as a start asks, its ready event held for
      `announce`. */
  function open(startOptions: IntegratedStartOptions, host?: string): IntegratedStarted {
    const id = `${host ? host + "#" : ""}int-${++count}`;
    const harness = harnessOf(startOptions.agent);
    const codex = harness.id === "codex";
    const antigravity = (harness.id as string) === "antigravity";
    const sessionId =
      startOptions.session ?? (options.mints || harness.caps.mintsOwnId ? null : `integrated-session-${count}`);
    const selected = startOptions.policy?.selected ?? preferences.get(harness.id) ?? "askFirst";
    const settings: IntegratedSettings = {
      ...(startOptions.policy ? { policy: { selected, effective: startOptions.readsOnly ? "plan" : selected,
        parentStanding: startOptions.policy.parentStanding, readsOnly: !!startOptions.readsOnly } } : {}),
      model:
        teamsModel(startOptions, harness.id) ??
        startOptions.model ??
        (codex ? "gpt-5-codex" : antigravity ? "gemini-4-neon" : RESOLVED),
      mode: options.ownMode ?? startOptions.mode ?? options.defaultMode ?? (codex ? "untrusted, workspace-write" : "default"),
      effort: startOptions.effort ?? null,
    };
    sessions.set(id, {
      agent: harness.id,
      caps: harness.caps,
      sessionId,
      settings,
      // A team's lead reads only when the team names a builder, as the core
      // sets it.
      readsOnly: startOptions.readsOnly ?? (startOptions.team !== undefined && leadOnlyReads(startOptions.team)),
      efforts: [],
      own: codex ? { ...(startOptions.agentSettings ?? {}) } : {},
      ownStarted: startOptions.agentSettings?.search ?? "cached",
      ready: null,
      heldReady: null,
      pending: [],
      told: new Map(),
      used: new Set(),
      turn: false,
      asked: new Map(),
      tasks: new Map(),
      subagents: new Map(),
      starts: new Map(),
      open: new Map(),
      streamed: new Map(),
      reporting: false,
      compacting: false,
      compactAsked: false,
      held: [],
      handed: null,
      ran: new Map(),
      recording: false,
      state: null,
      ended: false,
      seq: 0,
      limits: null,
      resumedAt: startOptions.session ? now() : null,
      started: startOptions,
      turned: false,
      undo: null,
    });
    // Before the caller has the id, as the core's own may arrive. An
    // agent that makes its own id says it here.
    const ready: Extract<IntegratedEventBody, { type: "ready" }> = {
      type: "ready",
      sessionId: sessionId ?? `agent-thread-${count}`,
      ...settings,
      version: "0.0.0-fake",
      models: antigravity ? ANTIGRAVITY_MODELS : harness.caps.listsModels ? CODEX_MODELS : MODELS,
      modes: menu(harness),
      efforts: efforts(settings.model),
      commands: !harness.caps.commands
        ? []
        : antigravity
          ? ANTIGRAVITY_COMMANDS
          : codex
            ? CODEX_COMMANDS
            : COMMANDS,
    };
    sessions.get(id)!.heldReady = ready;
    return { id, sessionId, ...compactionOf(startOptions) };
  }

  /** Forks the conversation of the running session a start names, as the
      core does: at rest only, where its harness forks, at a message only
      where it forks there; the fork's transcript goes as far as the
      message, and the start answers the fork's conversation. */
  function forkOf(startOptions: IntegratedStartOptions): IntegratedStarted {
    const from = startOptions.fork!;
    const parent = live(from.run);
    const why = unrested(parent);
    if (why !== null) throw new Error(`it cannot fork now: ${why}`);
    const product = harnessOf(parent.agent).product;
    if (!parent.caps.forks) throw new Error(`${product} cannot fork a conversation`);
    if (from.message !== undefined && !parent.caps.forksAtMessage)
      throw new Error(`${product} forks a conversation only from its end`);
    if (fake.forkRefusal !== null) throw new Error(fake.forkRefusal);
    const conversation = conversationOf(parent);
    if (conversation === null) throw new Error("there is nothing to fork yet");
    const written = transcripts.get(conversation) ?? [];
    const at =
      from.message === undefined
        ? written.length
        : written.findIndex((item) => item.event.type === "message" && item.event.message === from.message);
    if (at < 0) throw new Error(`No message found with message.uuid of: ${from.message}`);
    const started = open({
      ...startOptions,
      agent: parent.agent,
      project: parent.started.project,
      cwd: parent.started.cwd,
      session: undefined,
      model: parent.settings.model ?? undefined,
      mode: parent.settings.mode ?? undefined,
      effort: parent.settings.effort ?? undefined,
      agentSettings: chosenValues(parent),
    });
    const id = started.sessionId ?? sessions.get(started.id)!.heldReady!.sessionId;
    transcripts.set(id, JSON.parse(JSON.stringify(written.slice(0, at))) as Written[]);
    fake.forked.set(id, { from: conversation, message: from.message ?? null });
    fake.calls.push({ method: "start", options: startOptions, id: started.id });
    announce(started.id);
    // Claude Code names the entry a fork goes on from, also from the end.
    const entry = parent.agent === "claude-code" ? { entry: `${conversation}@${at}` } : {};
    const message = from.message === undefined ? {} : { message: from.message };
    const fork = { from: conversation, at: Date.now(), ...message, ...entry };
    return { ...started, sessionId: id, fork };
  }

  /** A fork nothing was said in, started again: it goes on as the fork it
      was, under its own id, or a new one for an agent that makes its own.
      Where the original no longer holds the message it was forked before,
      or forks are refused, it goes on as a fresh conversation, and says
      why. */
  function forkedAgain(startOptions: IntegratedStartOptions): IntegratedStarted {
    const again = startOptions.forked!;
    const held =
      again.message === undefined ||
      (transcripts.get(again.from) ?? []).some(
        (item) => item.event.type === "message" && item.event.message === again.message,
      );
    const why = fake.forkRefusal ?? (held ? null : `No message found with message.uuid of: ${again.message}`);
    const mints = options.mints === true || harnessOf(startOptions.agent).caps.mintsOwnId;
    const started = open({ ...startOptions, session: why !== null || mints ? undefined : startOptions.session });
    fake.calls.push({ method: "start", options: startOptions, id: started.id });
    announce(started.id);
    if (why !== null) return { ...started, unforked: why };
    const readied = fake.events.findLast((event) => event.id === started.id && event.type === "ready");
    const conversation =
      started.sessionId ??
      sessions.get(started.id)!.heldReady?.sessionId ??
      (readied?.type === "ready" ? readied.sessionId : null);
    if (conversation !== null) fake.forked.set(conversation, { from: again.from, message: again.message ?? null });
    return { ...started, sessionId: conversation, fork: again };
  }

  /** Where a start was given to compact, as the core answers it. */
  function compactionOf(startOptions: IntegratedStartOptions) {
    const asSet = startOptions.agent !== "codex" && options.compactsAsSet === true;
    return { compactAt: asSet ? null : (startOptions.compactAt ?? null), compactsAsSet: asSet };
  }

  /** Says a session just made is ready, unless the test holds it. */
  function announce(id: string) {
    if (fake.holdReady) return;
    const session = sessions.get(id)!;
    const ready = session.heldReady;
    session.heldReady = null;
    if (ready !== null) fake.emit(id, ready);
    if (session.settings.policy) fake.emit(id, { type: "conversationPolicy", policy: session.settings.policy });
    if (ready !== null && session.agent === "codex")
      fake.emit(id, { type: "agentSettings", settings: ownSettings(session) });
  }

  /** The values chosen for a Codex session's own settings, as the core
      keeps them. */
  function chosenValues(session: Session): AgentValues {
    return session.agent === "codex" ? { ...session.own } : {};
  }

  /** Why a session is not at rest, which going back takes, in the core's
      words; null when it is. */
  function unrested(session: Session): string | null {
    if (session.ready === null) return "the agent is not ready yet";
    if (session.turn || session.reporting) return "a turn runs";
    if (session.compacting) return "the conversation is being compacted";
    if (session.pending.length > 0) return "a message waits for a turn";
    if (session.asked.size > 0) return "the agent waits for an answer";
    if (session.subagents.size > 0) return "a subagent is still at work";
    return null;
  }

  function conversationOf(session: Session): string | null {
    return session.sessionId ?? session.ready?.sessionId ?? null;
  }

  /** The messages of the user's in a session's transcript as it is kept
      now, and how far each can be gone back to, by the core's rules. */
  function pointsOf(session: Session): IntegratedPoints {
    const conversation = conversationOf(session);
    if (conversation === null) return { points: [], why: null };
    const codex = session.agent === "codex";
    if (codex && fake.older.has(conversation)) return { points: [], why: OLDER };
    const written = transcripts.get(conversation) ?? [];
    let compacted = -1;
    written.forEach((item, at) => {
      if (item.event.type === "compacted") compacted = at;
    });
    const points: IntegratedPoint[] = [];
    written.forEach((item, at) => {
      const event = item.event;
      if (event.type !== "message" || points.some((point) => point.message === event.message)) return;
      const goes = codex
        ? event.state !== "taken"
        : points.length === 0 || at > compacted;
      points.push({
        message: event.message,
        conversation: goes,
        files: session.caps.filesBack && fake.files.has(event.message),
        why: goes ? null : codex ? TAKEN_INTO : COMPACTED,
      });
    });
    return { points, why: null };
  }

  /** Reads a conversation as far as a message from now on, as the core
      holds it there or Codex keeps it; answers the transcript as it was. */
  function cutAt(conversation: string, message: string): Written[] | null {
    const written = transcripts.get(conversation) ?? [];
    const at = written.findIndex(
      (item) => item.event.type === "message" && item.event.message === message,
    );
    if (at < 0) return null;
    transcripts.set(conversation, written.slice(0, at));
    return written;
  }

  /** Ends a session and starts it again as the core does: on the same
      start, on `conversation` or a new one, on the settings it runs on and
      a mode it offers, ready before the answer. */
  function again(id: string, session: Session, conversation: string | undefined) {
    const mode = session.settings.mode;
    const offered = menu(harnessOf(session.agent)).some((known) => known.value === mode);
    fake.end(id, true);
    const started = open({
      ...session.started,
      session: conversation,
      model: session.settings.model ?? undefined,
      mode: offered && mode !== null ? mode : undefined,
      effort: session.settings.effort ?? undefined,
    });
    const next = sessions.get(started.id)!;
    const ready = next.heldReady!;
    next.heldReady = null;
    fake.emit(started.id, ready);
    return { id: started.id, sessionId: ready.sessionId };
  }

  function live(id: string): Session {
    const session = sessions.get(id);
    if (!session || session.ended) throw new Error("no such session");
    return session;
  }

  /** Writes down what the agent writes into its transcript of an event:
      a message when a turn takes it, with what it said, the turn with the
      model it runs on where the agent keeps that, and what is said and
      done in whole. */
  function remember(session: Session, body: IntegratedEventBody, told: Map<string, Told>) {
    const conversation = session.sessionId ?? session.ready?.sessionId;
    if (!conversation) return;
    let written = transcripts.get(conversation);
    if (written === undefined) {
      written = [];
      transcripts.set(conversation, written);
    }
    if (session.agent === "codex") threads.add(conversation);
    const write = (event: IntegratedEventBody, model?: string | null) =>
      written.push({ at: now(), event, ...(model ? { model } : {}) });
    const said = (message: string) => told.get(message);
    switch (body.type) {
      case "turnStarted":
        // A message taken from the point held writes the cut down.
        if (body.messages.length > 0) heldConversations.delete(conversation);
        for (const message of body.messages)
          write({
            type: "message",
            message,
            state: "sent",
            error: null,
            text: said(message)?.text ?? null,
            images: said(message)?.images ?? [],
          });
        write(body, session.caps.turnModels ? session.settings.model : null);
        break;
      case "message":
        if (body.state === "taken")
          write({ ...body, text: said(body.message)?.text ?? body.text, images: said(body.message)?.images ?? [] });
        break;
      case "text":
      case "thinking":
        if (body.done) write(body);
        break;
      case "toolInput":
        if (body.delta === null) write(body);
        break;
      case "plan":
        if (session.agent !== "codex" || body.text !== null) write(body);
        break;
      case "permissionDecision":
      case "toolStarted":
      case "toolFinished":
      case "turnEnded":
      case "compacted":
      // A review's start and the review are read back as they came.
      case "reviewStarted":
      case "reviewed":
      // The transcript keeps the limit's refusal, which its history reads
      // back as the limit ahead of the turn's end.
      case "limitReached":
        write(body);
        break;
      case "command":
        if (body.state !== "queued" && body.state !== "running" && body.state !== "withdrawn") write(body);
        break;
    }
  }

  /** The next event's place among the session's events, where the core
      says. */
  function numbered(session: { seq: number }): { seq?: number } {
    session.seq += 1;
    return options.unmarked ? {} : { seq: session.seq };
  }

  /** A message event after the first, with nothing of what it said. */
  function movedOn(message: string, state: "taken" | "dropped" | "withdrawn") {
    return { type: "message" as const, message, state, text: null, images: [] };
  }

  /** Puts an event out with no bookkeeping, for the end of a session. */
  function say(id: string, body: IntegratedEventBody) {
    const session = sessions.get(id);
    const event = { ...body, id, ...(session === undefined ? {} : numbered(session)) } as IntegratedEvent;
    fake.events.push(event);
    for (const handler of handlers) handler(event);
  }

  /** Finishes the open calls `which` picks by their parent, as failed. */
  function close(id: string, which: (parent: string | null) => boolean) {
    const session = sessions.get(id)!;
    for (const [call, parent] of [...session.open]) {
      if (!which(parent)) continue;
      session.open.delete(call);
      session.streamed.delete(call);
      remember(session, {
        type: "toolFinished",
        call,
        parent,
        output: "",
        error: true,
        truncated: false,
        changes: [],
      }, new Map());
      say(id, {
        type: "toolFinished",
        call,
        parent,
        output: "",
        error: true,
        truncated: false,
        changes: [],
      });
    }
  }

  function handOver(id: string, message: string) {
    sessions.get(id)!.handed = message;
    fake.handed.push(message);
  }

  /** Hands a holding agent the next held message, once no turn runs and
      it has named the last one handed over. */
  function release(id: string) {
    const session = sessions.get(id);
    if (!options.holding || !session || session.ended) return;
    if (session.handed !== null && !session.pending.includes(session.handed))
      session.handed = null;
    if (session.turn || session.handed !== null) return;
    const next = session.held.shift();
    if (next) handOver(id, next.message);
  }

  /** Whether a command sent now waits: behind one that waits or runs, or
      in a session of Codex behind a running turn. */
  function commandWaits(session: Session): boolean {
    return session.ran.size > 0 || (session.agent === "codex" && session.turn);
  }

  /** Runs the first command that waits, once nothing holds it. */
  function nextCommand(id: string) {
    const session = sessions.get(id);
    if (!session || session.ended) return;
    if ([...session.ran.values()].some((ran) => ran.state === "running")) return;
    if (session.agent === "codex" && session.turn) return;
    const next = [...session.ran.values()].find((ran) => ran.state === "queued");
    if (next) fake.emit(id, { ...next, state: "running" });
  }

  /** What the agent does once a turn is over: compact, if it was asked. */
  function afterTurn(id: string) {
    const session = sessions.get(id);
    if (session?.compactAsked) later(() => compactNow(id));
  }

  function compactNow(id: string) {
    const session = sessions.get(id);
    if (!session || session.ended || session.turn || !session.compactAsked) return;
    session.compactAsked = false;
    fake.emit(id, { type: "turnStarted", messages: [] });
    fake.compaction(id, "asked");
    fake.context(id, 10, 200_000);
    fake.endTurn(id, "done", undefined, 0);
  }

  function streamed(
    id: string,
    type: "text" | "thinking",
    text: string,
    parent: string | null,
    pieces: number,
  ) {
    const block = `block-${++blocks}`;
    const size = Math.max(1, Math.ceil(text.length / Math.max(1, pieces)));
    for (let at = 0; at < text.length; at += size)
      fake.emit(id, { type, block, parent, text: text.slice(at, at + size), done: false });
    fake.emit(id, { type, block, parent, text, done: true });
  }

  /** Tells the state when it changed, as the core does. */
  function settle(id: string) {
    const session = sessions.get(id);
    if (!session || session.ended || session.state === "closing") return;
    const state =
      session.asked.size > 0
        ? "asking"
        : session.turn ||
            session.pending.length > 0 ||
            session.compacting ||
            session.subagents.size > 0 ||
            session.reporting
          ? "working"
          : "idle";
    if (state === session.state) return;
    session.state = state;
    fake.emit(id, { type: "state", state });
  }

  // Kept across a reload: every call made from outside is written down,
  // and a fake made anew plays them again before anything listens. Calls
  // the fake makes on itself, and what it does later of its own accord,
  // follow from those and are not written down.
  if (options.keep !== undefined) {
    const key = options.keep;
    const log: { name: string; args: unknown[]; at?: number }[] = (() => {
      try {
        return JSON.parse(sessionStorage.getItem(key) ?? "[]");
      } catch {
        return [];
      }
    })();
    const own = fake as unknown as Record<string, (...args: unknown[]) => unknown>;
    for (const name of Object.keys(own)) {
      const call = own[name];
      if (
        typeof call !== "function" ||
        [
          "subscribe",
          "snapshot",
          "history",
          "holdHistory",
          "releaseHistory",
          "holdAnswers",
          "releaseAnswers",
          "rewindPoints",
          "rewindPreview",
          "held",
        ].includes(name)
      )
        continue;
      own[name] = (...args: unknown[]) => {
        if (depth === 0 && !replaying) {
          log.push({ name, args, at: Date.now() });
          sessionStorage.setItem(key, JSON.stringify(log));
        }
        depth += 1;
        try {
          return call(...args);
        } finally {
          depth -= 1;
        }
      };
    }
    replaying = true;
    for (const { name, args, at } of [...log]) {
      playedAt = at ?? null;
      try {
        own[name](...args);
      } catch {
        // A call that failed the first time fails again, as it should.
      }
    }
    playedAt = null;
    replaying = false;
    fake.calls.length = 0;
    fake.events.length = 0;
  }

  return fake;
}
