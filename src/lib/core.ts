import { Channel, invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWebview } from "@tauri-apps/api/webview";
import { downloadDir, join } from "@tauri-apps/api/path";
import { Image } from "@tauri-apps/api/image";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { writeImage, writeText } from "@tauri-apps/plugin-clipboard-manager";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import {
  openUrl as openWithSystem,
  revealItemInDir,
} from "@tauri-apps/plugin-opener";
import { playChime } from "$lib/chime";
import { ACCOUNT_PAGES } from "$lib/accountPages";

/**
 * The one place the frontend talks to the Rust core.
 *
 * Everything else in `src/lib` is pure or renders; this module is the seam. It
 * exists as an interface rather than as scattered `invoke` calls for two
 * reasons: the shape of the core is worth stating in one place, and the
 * end-to-end tests can stand a fake behind it and drive the terminal for real
 * without emulating Tauri's internals.
 */

/** A harness id as the core describes it, checked by `isHarness`. */
export type HarnessId = string;

/** What a harness can do, as the core says. */
/** What a harness can do, as its own code in the core knows it. The window
    decides by these, never by a harness's id. */
export interface HarnessCaps {
  resumable: boolean;
  titles: boolean;
  acp: boolean;
  /** Can run as an integrated session, drawn by the window. */
  integrated: boolean;
  /** It mints a new session's id itself, which the window learns afterwards. */
  mintsOwnId: boolean;
  /** Where a terminal session's turns are heard from: the hooks Chord
      installs, where heard, or a log of the harness's own that the core reads. */
  turnSource: "hooks" | "log";
  /** Chord installs into a project what lets it hear a terminal session's
      turns end there and reach Chord's tools. Only a harness that is heard
      is started by another session or named by a workflow. */
  heard: boolean;
  /** Its hooks say the permission mode a terminal session runs in. */
  reportsMode: boolean;
  /** A conversation can go back to before a message of the user's. */
  goesBack: boolean;
  /** Going back in a conversation can put its files back as they were. */
  filesBack: boolean;
  /** A conversation at rest can be forked from its end: a new session goes
      on from everything said so far, and the original stays as it was. */
  forks: boolean;
  /** A conversation can also be forked from before a message of the
      user's, where it can go back to. */
  forksAtMessage: boolean;
  /** What the user types in a terminal session of the harness to fork it
      there, where it has such a command. Chord forks only the
      conversations it runs. */
  forkCommand: string | null;
  /** A conversation goes back, and goes on after a limit, by starting its
      run again from its record, and is held at the point until it does. */
  restartsOnGoingBack: boolean;
  /** A conversation a usage limit cut short can go on by itself. */
  goesOnAfterLimit: boolean;
  /** Its records judge whether a conversation that rested cold and large
      goes on from its notes, so the window asks before the next message.
      One whose records cannot is always taken up whole. */
  goesOnFromNotes: boolean;
  /** A session can run under one of the named profiles in its configuration. */
  hasProfiles: boolean;
  /** It lists its models at run time, and they go by that list's names. */
  listsModels: boolean;
  /** The one model Chord names for it is `default`, its own configured one,
      so a start names no model and its rows name the model it says it runs on. */
  defaultModelOnly: boolean;
  /** Its conversations say what their subagents are doing. */
  knowsSubagents: boolean;
  /** Its subagents are conversations of their own, each read from its
      records as any of its conversations is, under the id its task carries. */
  subagentThreads: boolean;
  /** It names a terminal session in the terminal's title, so a title in its
      records is one the user gave. */
  titleFromTerminal: boolean;
  /** A conversation takes slash commands, which it lists once ready. */
  commands: boolean;
  /** Chord can ask a conversation to compact, with what the summary should
      keep. One that cannot compacts on its own, or through a command of its
      own where it lists one. */
  compactsWhenAsked: boolean;
  /** Chord can ask a conversation to review code: the changes not
      committed, the branch against a base, a commit, or by the user's
      words. */
  reviews: boolean;
  /** A run compacts at the context figure Chord gives it, and keeps its
      cache for as long as Chord says. */
  compactsAtFigure: boolean;
  /** A message the user sends while a conversation waits on a question of
      its own settles the question, and is read in that turn. One that
      steers messages into a running turn takes it so only while the turn
      waits on nothing but the questions it answers. */
  messageClosesQuestions: boolean;
  /** Its record of a conversation names the model each turn ran on. */
  turnModels: boolean;
  /** What sending waiting messages now does: interrupt the turn, after
      which the harness takes them all at once, or add them to the turn
      without stopping it. */
  sendNow: "interrupts" | "steers";
  /** Its records give a terminal turn's tokens and context for the usage log. */
  turnUsage: boolean;
  /** Resumed afresh, it lets go of the instructions its conversation was
      first given. */
  forgetsInstructions: boolean;
  /** Resumed, it keeps its own subagent tools as its session started with
      them, since the settings that take them away under a workflow are
      given as it starts. */
  keepsSubagentTools: boolean;
  /** Its terminal draws a bullet before each thing a turn says or does,
      which tells a turn's output from housekeeping. */
  drawsTurnBullets: boolean;
  /** Its terminal takes a reasoning effort on its command line, so an
      effort chosen for a session reaches a terminal start and resume. */
  terminalEffort: boolean;
  /** How many times its terminal is pressed Ctrl+C to quit it: 0 for one
      that is hung up on at once. */
  quitPresses: number;
  /** Its terminal asks the user itself before another session is started,
      in each mode but full access: its mode is not compared before a
      start, and the mode it was started in stands for its mode. */
  asksBeforeStart: boolean;
  /** The minutes at rest after which a conversation's prompt cache is taken
      to have lapsed, or null where it never is. */
  coldAfterMinutes: number | null;
  /** The same for a conversation another session started, where that one
      keeps its cache for less long, or null where it does not. */
  startedColdAfterMinutes: number | null;
  /** Its conversations can be carried to another machine and continued there. */
  carries: boolean;
  /** Who runs a session's goal: the harness's own goals, or Chord's judge.
      Null for a harness whose sessions take no goal. */
  goals: GoalEngine | null;
  /** A goal can be given a budget of tokens, which the harness keeps. */
  goalBudget: boolean;
}

/** A harness as the core describes it: every list and label naming a
    harness in the window is built from these. */
export interface HarnessDescriptor {
  id: HarnessId;
  /** Its name as a product, such as Claude Code. */
  product: string;
  /** Its short name, such as Claude. */
  name: string;
  /** The program looked up on the PATH. */
  binary: string;
  /** The variable it reads its configuration directory from: empty for a
      harness no variable moves, which an account names no directory for. */
  dirVar: string;
  /** Its configuration directory under the home when that variable is not set. */
  defaultDir: string;
  setup: { command: string | null; link: string; oldest: [number, number, number] | null };
  signIn: {
    terminal: string;
    browser: string[];
    status: string[];
    oneAtATime: boolean;
    /** Templates substitute {product} and {binary} with the displayed names. */
    hint: string;
    noPlan: string;
    page: string;
    setupCommand: string;
    setupHint: string;
  };
  caps: HarnessCaps;
  /** Its permission modes, in the order its menus offer them. */
  modes: HarnessMode[];
  models: { id: string; label: string; tier: number | null }[];
  efforts: string[];
  modelListComplete: boolean;
  modelPrefix: string;
  /** What the window calls its profiles: one profile (`noun`), the file
      one is kept in with `{name}` for its name (`file`), and the file a
      session with no profile runs on (`base`). Empty for a harness with no
      profiles. */
  profiles: { noun: string; file: string; base: string };
  /** The start tool's `agent` argument takes its id for the harness, as
      that argument did before `harness` existed. */
  agentAlias: boolean;
  /** How its own goals are checked, as the window says it under a goal it
      runs, with `{product}` for its name. Empty for a harness that runs no
      goals of its own. */
  goalCheck: string;
  /** A goal it runs itself is found met by a check at the end of a turn,
      which the thread draws as a check. False where it says only that the
      goal is met, and for a harness that runs no goals of its own. */
  goalMetChecked: boolean;
  /** How a session of it is held to reading only. Absent from a core that
      does not say. */
  readsOnly?: ReadsOnlyHold;
}

/** How a harness holds a session to reading only: by refusing its tools
    that edit files whatever the mode; by a read-only sandbox, where what
    goes beyond it comes to the user if the mode asks at all; by a mode of
    its own that never edits the project; or by refusing each edit it asks
    about, which holds only in a mode that asks before one. */
export type ReadsOnlyHold = { by: "edits" } | { by: "sandbox" } | { by: "mode"; mode: string } | { by: "asks" };

/** A permission mode of a harness, as the core describes it. */
export interface HarnessMode {
  /** What the harness names it by. */
  id: string;
  /** What the menus call it. */
  label: string;
  /** What it lets a session do, where the harness's menu says. */
  description: string | null;
  /** Where it stands on the scale every harness shares, so that a mode of
      one can be held to a mode of another: 0 cannot edit, 1 asks before
      anything changes, 5 asks nothing. */
  standing: number;
  /** Chord starts a session in it and a session switches to it. */
  startable: boolean;
  /** A new session begins in it when it was the user's last choice. */
  kept: boolean;
  /** The mode a session begins in unless told otherwise, the one that asks
      before anything changes. */
  asksFirst: boolean;
  /** How the settings file holds it when kept, where that is as another
      mode with a reviewer beside it. */
  storedAs: { mode: string; reviewer: string } | null;
}

export interface DetectReport {
  id: string;
  path: string | null;
  /** What the core says of the harness as it is found. The window reads
      only whether it runs integrated here; its descriptor holds the rest. */
  caps: Pick<HarnessCaps, "resumable" | "titles" | "acp" | "integrated"> | null;
  /** False when the login shell could not be read, which changes what a
      missing binary means. */
  fromLoginShell: boolean;
}

/** One thing the app looks for on the machine: an agent or git. */
export interface SetupCheck {
  /** `claude-code`, `codex` or `git`. */
  id: string;
  name: string;
  /** The program looked up on the PATH. */
  binary: string;
  /** True for the agents, one of which the app needs. */
  agent: boolean;
  /** Where the program was found, null when it was not. */
  path: string | null;
  version: string | null;
  /** For a found agent, whether the credentials of a sign-in are there;
      null for git and for an agent that was not found. */
  signedIn: boolean | null;
  /** The oldest version Chord's conversations need, when the version found is
      older than it. Absent from a core that does not say. */
  olderThan?: string | null;
  /** The command that installs it on this platform, when there is one, and
      the page that says more. */
  install: { command: string | null; link: string };
}

/** What a harness runs, as the Setup tab's row shows it: the commands it
    starts a session with, then the arguments a start adds, its checks and
    sign-in commands, its hooks file and what its conversation sets in the
    environment, where it has each. */
export interface ManifestCommands {
  conversation: string | null;
  terminal: string;
  resume: string | null;
  model: string | null;
  effort: string | null;
  mode: string | null;
  prompt: string | null;
  version: string | null;
  signIn: string | null;
  signInBrowser: string | null;
  status: string | null;
  hooksFile: string | null;
  env: string | null;
}

/** A manifest an agent asked to save, checked by the core with the
    settings' own loader: the file it goes to, its text whole and the hash
    of it, which writing it gives back. */
export interface ManifestChecked {
  file: string;
  /** The folder it is written in, and its whole path there. */
  folder: string;
  path: string;
  text: string;
  hash: string;
  product: string;
  binary: string;
  commands: ManifestCommands;
  /** The file a change replaces, as it is now. */
  previous: {
    text: string;
    hash: string;
    commands: ManifestCommands | null;
    /** Whether its switch is on. */
    on: boolean;
  } | null;
}

/** A harness file in `~/.chord/harnesses`, as the Setup tab lists it. */
export interface ManifestHarness {
  /** The file's name in the folder. */
  file: string;
  /** The harness's id, product and program, where the file reads. */
  id?: string | null;
  product?: string | null;
  binary?: string | null;
  /** The commands it runs, as the file gives them: a conversation in
      Chord, a new terminal session and a resumed one, where it has each. */
  conversation?: string | null;
  terminal?: string | null;
  resume?: string | null;
  /** The arguments added to a start for a model, an effort, a mode and a
      first prompt, without the program, where it has each. */
  model?: string | null;
  effort?: string | null;
  mode?: string | null;
  prompt?: string | null;
  /** The command lines that read its version, sign in, sign in in a
      browser and say whether it is signed in, where it has each. */
  version?: string | null;
  signIn?: string | null;
  signInBrowser?: string | null;
  status?: string | null;
  /** The file inside a project its hooks are written to, where it has one. */
  hooksFile?: string | null;
  /** What its conversation sets in the environment, as `KEY=value`
      entries, where it sets anything. */
  env?: string | null;
  /** The SHA-256 of the file as listed, which turning it on approves. */
  hash?: string | null;
  /** Whether its conversations run in Chord, and whether Chord hears its
      turns end. */
  integrated: boolean;
  heard: boolean;
  /** Whether the switch is on for the file as it is now. */
  on: boolean;
  /** Whether it was turned on and the file changed since. */
  changed: boolean;
  /** Whether the running core offers it. A switch that differs takes
      effect when Chord starts again. */
  running: boolean;
  /** The shell or interpreter its commands start, as the file names it:
      its program, or the one `env` starts. Its arguments are code that
      program runs. */
  interpreter?: string | null;
  /** Where its program is on the PATH, for a file that reads. */
  found?: string | null;
  /** Where a program of its name is on the PATH when its version output does
      not match the manifest's `version_pattern`: another program's. */
  other?: string | null;
  /** Why it adds no harness: it does not read, or its id is taken. */
  error?: string | null;
  /** The machine the file came from through the Chord account, for one
      that is off and holds the text another machine wrote last; empty
      where that machine's name is not known. A label only: it is not
      proof of who wrote the file. */
  from?: string | null;
  /** For a harness the running core offers whose file a removal from the
      account deleted, the machine it was removed on, empty where its name
      is not known. Nothing else is listed of it but its name. */
  removedBy?: string | null;
  /** How many other machines of the account a removal reaches, where the
      harness files sync. */
  others?: number | null;
}

/** What About shows and copies. */
export interface AboutInfo {
  version: string;
  /** The system, as `macOS`, `Windows` or `Linux`. */
  os: string;
  /** The processor, as `arm64` or `x86_64`. */
  arch: string;
  /** The commit the app was built from, short, when the build knew it. */
  commit: string | null;
  /** The system's version, as `27.2`, when it can be read. */
  osVersion: string | null;
  /** This run of the app, the same for every call until it quits. */
  run: string;
  /** The run of the app that last ended in order, where it ended for an
      update: a newer version of the app was in place of it on the disk.
      Null for any other end. */
  updateRun: string | null;
}

/** What the app found on the machine, in the order it is shown. */
/** The chats folder, and the files in it, as paths inside it, that the
    workbench did not write and that can change what an agent does there:
    instruction files, the agents' settings, hooks or servers not its own. */
export interface ChatsFolder {
  dir: string;
  foreign: string[];
}

export interface Setup {
  checks: SetupCheck[];
  /** False when the login shell could not be read, so a program that was
      not found may be there all the same. */
  fromLoginShell: boolean;
}

/** The directories of one account by harness id: where each harness the
    account names one for keeps its configuration. A harness left out runs
    on its own. Spelled as the user wrote them, `~` standing for the home of
    the machine the session runs on. */
export type AccountDirs = Partial<Record<HarnessId, string>>;

/** One account as the settings hold it. */
export interface StoredAccount {
  directories: AccountDirs;
}

/** An agent and the name of one of its models. */
export interface WorkflowModel {
  agent: HarnessId;
  model: string;
}

/** A step that does the task, with how many sessions may run at once. An
    empty `models` allows any model. */
export interface WorkStep {
  kind: "work";
  name: string;
  models: WorkflowModel[];
  parallel: number;
}

/** A step that checks the work. It passes when each condition that is on
    holds; otherwise the work goes back to the earlier step `backTo`, at
    most `limit` times, and then the user is asked. */
export interface ReviewStep {
  kind: "review";
  name: string;
  models: WorkflowModel[];
  reviewerApproves: boolean;
  orchestratorAgrees: boolean;
  backTo: string;
  limit: number;
}

export type WorkflowStep = WorkStep | ReviewStep;

/** A workflow in the settings file that does not read or keep the rules.
    It is not used, and the file keeps it where it stood, with the default
    and the project choices that named it, until the user removes it. */
export interface UnreadWorkflow {
  name: string | null;
  /** The rule it breaks. */
  reason: string;
  /** The entry as the file holds it. */
  entry: unknown;
  /** Where it stands in the file's list. */
  at: number;
  /** Whether the file names it as the workflow new sessions start with. */
  default: boolean;
  /** The projects whose choice names it. */
  projects: string[];
}

/** The model a session starts on, and the steps it hands out. */
export interface Workflow {
  name: string;
  orchestrator: WorkflowModel;
  steps: WorkflowStep[];
  /** Whether the orchestrator delegates only through the workbench's start
      tool, with the agent's own subagent tools taken away. On when left
      out, which is how the settings file keeps it on. */
  startOnly?: boolean;
}

export interface SpawnOptions {
  /** What another computer's window needs to show it. */
  about?: About;
  agent: HarnessId;
  project: string;
  /** Where to run when that is not the project: a worktree under it. */
  cwd?: string;
  /** Resume an existing session rather than starting a new one. */
  session?: string;
  /** What the session's tools name it by, given to the agent's
      environment. */
  token?: string;
  /** The first prompt, for a fresh session started with one. */
  prompt?: string;
  /** The model to run on, by the name the agent takes on its command
      line. The agent's own default when left out. */
  model?: string;
  /** The mode to start in, by the name the agent's integrated sessions
      offer it under: the one the conversation last ran in where the window
      knows it. The agent's own settings decide when left out. */
  mode?: string;
  /** Where the agent keeps its configuration and login, when the session
      runs under an account of the user's own. The agent's own directory
      when left out. */
  configDir?: string;
  /** The Codex profile a Codex session runs under, by a name
      `harnessProfiles` lists for the account. None when left out. */
  profile?: string;
  /** A workflow's instructions, for a session that follows one: added to
      what the agent tells itself, and the session has the workbench's
      tools whatever its project was told about live updates. */
  instructions?: string;
  /** With instructions, whether the agent's own subagent tools are taken
      away so that it delegates only through the start tool. */
  startOnly?: boolean;
  /** For a resumed session, whether what it is told now, its instructions
      or none, differs from what its conversation was first given, so an
      agent that records the first lets go of it. */
  afresh?: boolean;
  /** The context, in tokens, at which the agent compacts the conversation
      on its own, for an agent that takes one. Its own default when left
      out. */
  compactAt?: number;
  /** How long Claude Code keeps its prompt cache, `5m` or `1h`, where the
      user set no lifetime of their own. Its own default when left out. */
  cacheTtl?: "5m" | "1h";
  /** The reasoning effort to start at, for an agent whose terminal takes one
      (`terminalEffort`). Its own default when left out. */
  effort?: string;
  /** For a Claude Code conversation resumed in a terminal while it is held
      at the point it went back to (`integratedHeld`): the user agreed to
      bring back what that point left out, which the terminal shows and
      goes on with, and the point is let go. Without it such a start fails
      with an error `isHeld` knows. */
  bringBack?: boolean;
  /** The agent session id of the session that started this one, for the
      plugins to be told. */
  starter?: string;
  /** Whether `cwd` is a worktree the window made for this session, and
      not one it found or another session's. */
  madeWorktree?: boolean;
  /** The request a plugin made for this session, which the user allowed:
      the session is that plugin's to send to, this run and every run of it
      after. */
  pluginStart?: string;
  /** The agent session id of the conversation this one goes on from the
      notes of, for the plugins to be told. */
  continues?: string;
  /** What the session's row reads as, for the plugins to be told. Absent
      while nothing names it. */
  name?: string;
  /** The harness's own agent the session runs as, by name: one of the
      user's own installed agents that runs as itself. The core refuses the
      start for any other. Absent for the harness's default agent. */
  harnessAgent?: string;
  /** The agent's own settings the session starts on, by key, such as
      Codex's speed, given on its command line. One the agent does not have
      is left out. */
  agentSettings?: AgentValues;
  cols: number;
  rows: number;
}

/** What starting a session hands back: the pty to talk to, and the session id
    the agent was told to use, which is what resuming takes later. Null for an
    agent that mints its own id; `onSessionIdentified` reports it once the
    agent has written it down. */
export interface Spawned {
  ptyId: string;
  sessionId: string | null;
}

/** An integrated session: the agent run as a process the core talks to in
    messages, with no terminal. Started like a pty session, except that the
    window draws the conversation from `onIntegratedEvent`.

    Events can name an id before the call that hands it back resolves:
    `ready` may come before `integratedStart` resolves, so the caller keeps
    the events of an id it does not know yet and plays them once it does.
    A message's id is the caller's own, chosen before it sends. */
export interface IntegratedStartOptions {
  /** What another computer's window needs to show it. */
  about?: About;
  agent: HarnessId;
  project: string;
  /** Where to run when that is not the project: a worktree under it. */
  cwd?: string;
  /** Resume an existing session rather than starting a new one. */
  session?: string;
  /** What the session's tools name it by, as for `spawn`. */
  token?: string;
  /** The model to run on, by the name the agent takes. */
  model?: string;
  /** The mode to start in, one of those `ready` lists. */
  mode?: string;
  /** The effort to start at, one of those `ready` lists. */
  effort?: string;
  /** The account's configuration directory, as for `spawn`. */
  configDir?: string;
  /** The whole account the session runs under, each harness's directory:
      the account Chord's goal judge runs under when it is another
      harness than the session's. */
  account?: AccountDirs;
  /** The Codex profile a Codex session runs under, as for `spawn`. */
  profile?: string;
  /** A workflow's instructions, for a session that follows one, as for
      `spawn`: it is started where a tool server can reach it or not at
      all. */
  instructions?: string;
  /** With instructions, whether the agent's own subagent tools are taken
      away, as for `spawn`. */
  startOnly?: boolean;
  /** For a resumed session, whether what it is told now differs from what
      its conversation was first given, as for `spawn`. */
  afresh?: boolean;
  /** The context at which the agent compacts on its own, as for `spawn`. */
  compactAt?: number;
  /** The context at which Claude Code is told, once while a turn runs on
      past it, to bring its notes up to date and end the turn. */
  wrapUpAt?: number;
  /** How long Claude Code keeps its prompt cache, as for `spawn`. */
  cacheTtl?: "5m" | "1h";
  /** Whether the session starts reading only: the agent's own tools that
      change files are refused whatever the mode allows. Absent, it reads
      only where it is a member that reads only of a run that holds. */
  readsOnly?: boolean;
  /** The session that started this one, as for `spawn`. */
  starter?: string;
  /** Whether `cwd` is a worktree made for this session, as for `spawn`. */
  madeWorktree?: boolean;
  /** The plugin's request the user allowed this session for, as for
      `spawn`. */
  pluginStart?: string;
  /** The agent session id of the conversation this one goes on from the
      notes of, for the plugins to be told. */
  continues?: string;
  /** What the session's row reads as, for the plugins to be told. Absent
      while nothing names it. */
  name?: string;
  /** The harness's own agent the session runs as, by name: one of the
      user's own installed agents that runs as itself. The core refuses the
      start for any other. Absent for the harness's default agent. */
  harnessAgent?: string;
  /** The team a lead session is started with, by name: the team's run
      begins before the first turn and its gates hold from then on. */
  team?: string;
  /** The lead is started again leading `team`, as its row says: its run
      goes on, an ended one holding again, and one no longer kept begins
      with the team as in use. */
  again?: boolean;
  /** The lead takes `team` up partway through its conversation: its run
      begins anew from the commit its folder is at, what is not committed
      counting as its change, and whatever run it had is removed. */
  fromHere?: boolean;
  /** Which of `model` and `effort` are only the user's last choice for
      the agent: a lead's first start with a team takes the team's
      instead, where the team gives one. */
  lastChosen?: { model: boolean; effort: boolean };
  /** The agent's own settings the session starts on, by key, such as
      Codex's speed. One the agent does not have is left out. */
  agentSettings?: AgentValues;
  /** For a session another started as one of its agents: the starter's
      token, the agent's title and the prompt it is started with. Where the
      starter is in a team's run, the session joins it, and an agent the
      team lacks is not started. */
  joining?: Joining;
  /** The new session forks the conversation of a running session at rest:
      from before the message of the user's `message` names, or from its
      end. The start answers once the fork is ready, and fails with the
      harness's words where it refuses. */
  fork?: ForkFrom;
  /** The session is a fork nothing was said in yet, started again, as
      after a restart: where it was forked from. The core forks that again,
      under the id `session` names where its harness takes one, or resumes
      the fork where its harness kept it, and keeps it as a fork once
      something is said in it. */
  forked?: SessionFork;
}

/** What a fork goes on from: the running session, by the id its start
    answered, and the message of the user's it forks before, or none for
    the end of its conversation. */
export interface ForkFrom {
  run: string;
  message?: string;
}

/** What a session started as an agent tells the core of who asked for it. */
export interface Joining {
  by: string;
  agent: string;
  brief?: string;
}

/** What starting an integrated session hands back: the id every other
    command and every event names it by, and the conversation's id where
    the workbench knows it at the start, the one it chose or resumes. An
    agent that makes its own ids has none yet: `ready` carries the agent's
    id either way, and that is the one resuming takes. */
export interface IntegratedStarted {
  id: string;
  sessionId: string | null;
  /** The context the agent was given to compact at, null for none, where
      the core says. */
  compactAt?: number | null;
  /** Whether the user's own figure for the agent wins over any given,
      where the core says. */
  compactsAsSet?: boolean;
  /** Why a lead started again with its team leads none, where it does:
      the team is no longer in use, no run of it is kept, or agents and
      teams are switched off. */
  ledNone?: LedNone;
  /** For a fork, where it was forked from, as the core keeps it until
      something is said in it. */
  fork?: SessionFork;
  /** For a fork nothing was said in, started again, why it could not be
      made again, where it could not: the session goes on as a fresh
      conversation instead. */
  unforked?: string;
}

/** Why a lead started again with its team leads none. */
export type LedNone = "gone" | "notKept" | "off";

/** Where `integratedTrust` records the user's yes. */
export type IntegratedTrustOptions = Pick<
  IntegratedStartOptions,
  "agent" | "project" | "cwd" | "configDir"
>;

/** What `signIn` runs: the agent's own sign-in for the account whose
    directory is given, the agent's own with none, under an id the window
    chose, which `signInCancel` names. */
export interface SignInOptions {
  id: string;
  agent: HarnessId;
  configDir?: string;
}

/** How a sign-in ended: the agent says the account is signed in, it did
    not sign in for the reason given, or the user cancelled it. */
export type SignInOutcome =
  | { outcome: "signedIn" }
  | { outcome: "failed"; reason: string }
  | { outcome: "cancelled" };

/** What a start fails with, before the folder, in a folder the agent does
    not hold as trusted. The window asks the user, and on a yes records it
    with `integratedTrust` and starts again. */
export const INTEGRATED_UNTRUSTED = "untrusted";

/** Whether a failed `integratedStart` failed because the folder is not
    trusted. */
export function isUntrusted(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error);
  return message.startsWith(`${INTEGRATED_UNTRUSTED}:`);
}

/** What a terminal start of a Claude Code conversation held at the point
    it went back to fails with, before the reason, unless the user agreed to
    bring back what that left out: the window asks, and on a yes starts it
    again with `bringBack`. */
export const HELD = "held";

/** Whether a failed `spawn` failed because the conversation is held at the
    point it went back to. */
export function isHeld(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error);
  return message.startsWith(`${HELD}:`);
}

/** An image attached to a message: base64 data and its media type, one of
    png, jpeg, gif or webp. An image of a history read with its images
    apart has no data and a `ref` in its place, which `historyImages` reads
    it by from the history it came in; `from` is that history, which the
    window sets on it. */
export interface IntegratedImage {
  mediaType: string;
  data: string;
  ref?: string;
  from?: HistoryOf;
}

/** Whose history a session's is: its conversation id, the project, the
    folder under it the session ran in, and the account's configuration
    directory. */
export interface HistoryOf {
  agent: HarnessId;
  project: string;
  cwd?: string;
  session: string;
  configDir?: string;
}

/** An answer to a permission request. `allowSession` and `allowAlways`
    keep what their offer says they remember; `deny` lets the turn go on
    and `cancel` stops it. */
export type PermissionChoice =
  | "allow"
  | "allowSession"
  | "allowAlways"
  | "deny"
  | "cancel";

/** One answer a permission request takes. `remembers` says, in words to
    show, what the choice keeps beyond this call; `message` whether it
    carries the user's words to the agent. A choice with nothing precise to
    remember is never offered. */
export interface PermissionOffer {
  choice: PermissionChoice;
  remembers: string | null;
  message: boolean;
}

/** What a session is doing, for its row. `working` while a turn runs, a
    message waits, the conversation is compacted or a subagent is at work
    or about to report; `asking` while a permission or a question waits for
    an answer; `idle` otherwise. */
export type IntegratedState = "working" | "asking" | "idle";

/** How the waiting messages were sent now, as `integratedSendNow` says. */
export interface IntegratedSentNow {
  sendNow: "stopped" | "delivering" | "nothingWaiting";
}

/** What the session runs on, as `integratedConfigure` answers it. */
export interface IntegratedSettings {
  model: string | null;
  mode: string | null;
  effort: string | null;
}

/** What the session runs on and whether it reads only, as the core keeps
    them; `readsOnly` is absent from a core that does not say. `agent`
    holds the agent's own settings chosen for the session. */
export interface IntegratedRunsOn extends IntegratedSettings {
  readsOnly?: boolean;
  agent?: AgentValues;
}

/** The agent's own settings, by key, each a short word. */
export type AgentValues = Record<string, string>;

/** One of the agent's own settings beyond the model, the mode and the
    effort, such as Codex's speed: what it is set to, what the agent runs
    on when nothing sets it, and its choices. `chosen` is the value the
    session was given, where the start or the user gave one, and `unchosen`
    what a session given none runs on, which the user's configuration may
    move from the default. `held` says why the value does not
    apply now, and `later` when a value set now applies, where that is not
    the next message. */
export interface AgentSetting {
  key: string;
  name: string;
  value: string;
  default: string;
  unchosen: string;
  chosen?: string;
  choices: { value: string; name: string; description: string | null }[];
  held?: string;
  later?: string;
}

export interface IntegratedHunk {
  oldStart: number;
  oldLines: number;
  newStart: number;
  newLines: number;
  /** Each starting with `+`, `-` or a space. */
  lines: string[];
}

/** A file a tool call changed: `create` with its content, `update` with
    its hunks, `delete` with neither, `move` with `to` and hunks if it also
    changed. Paths have the host on them for a remote session. */
export interface IntegratedFileChange {
  path: string;
  kind: "create" | "update" | "delete" | "move";
  to: string | null;
  hunks: IntegratedHunk[];
  content: string | null;
  /** The content or the hunks were cut short. */
  truncated: boolean;
}

/** The tokens a turn took: all the model read, cached or not, with how
    many came from a cache, and all it wrote, with how many were
    reasoning. */
export interface IntegratedUsage {
  inputTokens: number;
  cachedTokens: number;
  outputTokens: number;
  reasoningTokens: number;
}

/** What sort of tool a call is, whatever the agent calls it. */
export type IntegratedToolKind =
  | "command"
  | "edit"
  | "read"
  | "search"
  | "web"
  | "mcp"
  | "agent"
  | "subagents"
  | "other";

export interface IntegratedPlanStep {
  text: string;
  status: "pending" | "active" | "done";
}

/** One thing the agent asks. `multiple` when more than one option may be
    picked; `secret` when the answer is one not to show, such as a
    password, which no window is told; `other` when the user may answer in
    words of their own rather than with an option; `optional` when it may
    be sent with no answer, as an empty list. A core that does not say
    asks for every answer. */
export interface IntegratedQuestion {
  header: string | null;
  question: string;
  options: { label: string; description: string | null }[];
  multiple: boolean;
  secret: boolean;
  other: boolean;
  optional?: boolean;
}

/** One window of an account's usage limits. `session` is the five hours
    a session of work is metered by, `weekly` the week over every model,
    and `weeklyScoped` the week for the one model `model` names. `percent`
    is how much of the window is used, 0 to 100; `resetsAt` when it starts
    over, in seconds since the epoch, where the agent says; `severity` how
    near its end the agent reads it, where it gives a reading. The core
    passes a window whose reset time has gone by as the agent said it. */
export interface IntegratedLimitWindow {
  kind: "session" | "weekly" | "weeklyScoped";
  model: string | null;
  percent: number;
  resetsAt: number | null;
  severity: "normal" | "warning" | "reached" | null;
}

/** A slash command or skill the agent takes at the start of a message,
    named without its slash. `hint` is what it takes after its name;
    `skill` says it is a skill rather than a command, as far as the agent
    has said; `builtin` that it is the agent's own; `source` where one that
    is not comes from, in the agent's words. */
export interface IntegratedCommand {
  name: string;
  /** Other names the agent takes as this command, left out when none. */
  aliases?: string[];
  description: string | null;
  hint: string | null;
  skill: boolean;
  builtin: boolean;
  source: string | null;
}

/** Where a command of the user's stands: waiting, running, or over, as
    the `command` event says. */
export type IntegratedCommandState =
  | "queued"
  | "running"
  | "done"
  | "stopped"
  | "timedOut"
  | "failed"
  | "withdrawn"
  | "dropped";

/** A session's news, by `type`. Text, thinking, tool calls, plans and
    requests carry `parent`: the tool call that started the subagent they
    belong to, or null in the main conversation. */
export type IntegratedEventBody =
  /** Sent once, before anything else. `sessionId` is the agent's id for
      the conversation, the one resuming takes, whatever the start said.
      `efforts` are those of the model it runs on; each model lists its
      own. */
  | {
      type: "ready";
      sessionId: string;
      model: string | null;
      mode: string | null;
      effort: string | null;
      version: string | null;
      models: {
        value: string;
        name: string | null;
        description: string | null;
        /** From the least to the most, where the agent lists them so. */
        efforts: string[];
        /** What each effort does, in the agent's words, for those it
            words. */
        effortDescriptions?: Record<string, string>;
        /** The model it stands for, where the agent says, as Claude
            Code does for an alias and for its default. */
        resolved?: string;
        /** The agent marks it as its default in the list, whatever the
            user's configuration names. */
        isDefault?: boolean;
      }[];
      modes: { value: string; name: string; description: string | null }[];
      efforts: string[];
      commands: IntegratedCommand[];
      /** The model a session given none runs on, where the user's own
          configuration names one. */
      defaultModel?: string | null;
    }
  /** The slash commands and skills changed, or the agent said more of
      which is which; all of them as they now are. */
  | { type: "commands"; commands: IntegratedCommand[] }
  /** The user named the conversation through the agent's rename command. */
  | { type: "titled"; title: string }
  /** The agent gave the conversation a title of its own, which names the
      session unless the user named it. */
  | { type: "agentTitled"; title: string }
  /** The model, mode or effort changed; all as they now are. */
  | {
      type: "configured";
      model: string | null;
      mode: string | null;
      effort: string | null;
      efforts: string[];
    }
  /** Reading only was turned on or off. While on, the agent's own tools
      that change files are refused. A session started reading only says
      so right after `ready`. */
  | { type: "readsOnly"; on: boolean }
  | { type: "agentSettings"; settings: AgentSetting[] }
  /** Where a sent message stands before the turn that answers it: sent
      to the agent with nothing ahead of it, waiting behind a running turn,
      taken into the running turn, dropped, or withdrawn: taken back by the
      user before the agent took it. The first event for a message, `sent`
      or `queued`, carries its text and images as they were sent, so any
      window can draw it; the others carry neither. */
  | {
      type: "message";
      message: string;
      state: "sent" | "queued" | "taken" | "dropped" | "withdrawn";
      error: string | null;
      text: string | null;
      images: IntegratedImage[];
      /** A command about the session's goal, drawn as a goal line rather
          than as a message of the user's. */
      goal?: boolean;
      /** The computer that sent it, on its first event, or took it back,
          on `withdrawn`, where one connected to the machine's daemon did. */
      by?: By;
    }
  /** Where a command of the user's stands: a line typed with a leading
      `!`, run in the session's folder, whose output the agent takes
      without a turn. `command` is the id the window chose for it and
      `text` the command itself, without the `!`, on every event. The
      first event is `queued`, while it waits behind a turn or another
      command, or `running`; the last is any other state, with `output`,
      all of it that was kept, which `truncated` says was cut short, and
      `exitCode` where it exited. A command `done` with an exit code other
      than zero exited with an error; `failed` could not run, `error` says
      why. */
  | {
      type: "command";
      command: string;
      state: IntegratedCommandState;
      text: string;
      exitCode: number | null;
      output: string | null;
      truncated: boolean;
      error: string | null;
    }
  /** The next piece of a running command's output. Pieces may be left
      out, which a `skipped` event says; the output the command ends with
      holds all that was kept. */
  | { type: "commandOutput"; command: string; delta: string }
  /** The messages the turn answers, by the ids they were sent with; one
      turn may answer several. Empty for a turn the agent began itself. */
  | { type: "turnStarted"; messages: string[] }
  /** `totalCostUsd` is the agent's running total for its process, not the
      turn's cost; `durationMs` and `usage` are the turn's own. `activity`
      is the core's count of what the session took up, which its goal loop
      uses and the window does not. */
  | {
      type: "turnEnded";
      outcome: "done" | "interrupted" | "failed";
      error: string | null;
      totalCostUsd: number | null;
      durationMs: number | null;
      usage: IntegratedUsage | null;
      activity?: number;
    }
  /** While a block streams `done` is false and `text` the piece that came;
      once complete `done` is true and `text` the whole block. */
  | { type: "text"; block: string; parent: string | null; text: string; done: boolean }
  | { type: "thinking"; block: string; parent: string | null; text: string; done: boolean }
  /** `name` is the agent's own name for the tool, `kind` what sort it is. */
  | {
      type: "toolStarted";
      call: string;
      parent: string | null;
      name: string;
      kind: IntegratedToolKind;
    }
  /** `delta` while the input streams as JSON text; `input` once whole, in
      the agent's own shape. */
  | {
      type: "toolInput";
      call: string;
      parent: string | null;
      delta: string | null;
      input: unknown;
      truncated: boolean;
    }
  | { type: "toolOutput"; call: string; parent: string | null; delta: string }
  /** A call the turn ended without finishing finishes as an error with no
      output. */
  | {
      type: "toolFinished";
      call: string;
      parent: string | null;
      output: string;
      error: boolean;
      truncated: boolean;
      changes: IntegratedFileChange[];
    }
  /** The agent's plan, whole each time: written out, or as steps. */
  | {
      type: "plan";
      call: string | null;
      parent: string | null;
      text: string | null;
      steps: IntegratedPlanStep[];
    }
  /** Everything the turn has changed so far, as one unified diff. */
  | { type: "turnDiff"; diff: string; truncated: boolean }
  /** Answered with `integratedAnswer` and one of `choices`. */
  | {
      type: "permissionAsked";
      request: string;
      call: string | null;
      parent: string | null;
      tool: string;
      /** The tool's name as the agent made it, where `tool` shows it
          shorter. */
      requested?: string;
      input: unknown;
      truncated: boolean;
      description: string | null;
      path: string | null;
      /** It asks because the session reads only: allowing it lets the
          session change files. */
      readsOnly: boolean;
      choices: PermissionOffer[];
      /** A web page an MCP server asks the user to open, the server being
          `tool`: allowing it opens the page in the browser. */
      page?: string;
      /** An earlier run of the conversation asked it and Chord's restart
          cut it off: the answer goes to the agent as the user's message,
          and allowing lets the agent make the same call again without
          asking. */
      beforeRestart?: boolean;
    }
  /** Answered with `integratedReply`. */
  | {
      type: "questionAsked";
      request: string;
      call: string | null;
      parent: string | null;
      questions: IntegratedQuestion[];
      /** An earlier run of the conversation asked it and Chord's restart
          cut it off: the answer goes to the agent as the user's message,
          naming the question. */
      beforeRestart?: boolean;
    }
  /** A permission or a question was answered, from this window or
      another: a permission with its choice, a question with `allow` and
      the answers, or `deny` and none when declined. A secret question's
      answer is left out, as null in its place. `message` is what went to
      the agent with a denial. `inChat` names the user's message that
      settled a question in place of an answer. */
  | {
      type: "answered";
      request: string;
      choice: PermissionChoice;
      answers: (string[] | null)[] | null;
      message: string | null;
      inChat?: string;
      /** The computer that answered, where one connected to the machine's
          daemon did. */
      by?: By;
    }
  /** The agent stopped waiting for that permission or question. */
  | { type: "withdrawn"; request: string }
  /** `ambient`: housekeeping the agent does on its own account, which
      never keeps the session working and may be left out of the
      conversation. */
  | {
      type: "taskStarted";
      task: string;
      call: string | null;
      kind: "agent" | "shell" | "other";
      description: string | null;
      prompt: string | null;
      background: boolean;
      ambient: boolean;
      /** A subagent's kind as its agent names it, where it says it apart
          from the call that started it. */
      role?: string | null;
      /** The name its agent gave a subagent, where it gives one. */
      nickname?: string | null;
      /** The conversation of its own a subagent works in, where it has
          one. Each run of work in it is a task of its own, under the call
          that set it working; the first run's task is the thread. */
      thread?: string | null;
    }
  | {
      type: "taskProgress";
      task: string;
      call: string | null;
      tool: string | null;
      description: string | null;
      /** Its kind and name, where the agent has only now said them. */
      role?: string | null;
      nickname?: string | null;
    }
  /** `lost`: ended without a word of how, by the time the agent's turn or
      its work as a whole was over. `reports`: the agent reports it in a
      turn of its own, which it begins by itself once no turn runs. */
  | {
      type: "taskFinished";
      task: string;
      call: string | null;
      status: "completed" | "failed" | "stopped" | "lost";
      summary: string | null;
      reports: boolean;
    }
  | { type: "compacting" }
  /** What the agent said of the session's goal, drawn as a goal line in
      place of the lines that carried it. */
  | { type: "goal"; said: GoalSaid; command?: string; setting?: number }
  /** What an agent that keeps its own goal, as Codex does, has of it, in
      the order it told it. The core keeps it with the conversation's goal
      and holds it back from the window; one reaches the window only from a
      core without a session store. */
  | { type: "goalReport"; conversation: string; goal: Record<string, unknown> | null; order: number }
  /** `asked` when the user or the window asked for it, `full` when the
      context window was full. */
  | {
      type: "compacted";
      reason: "asked" | "full" | null;
      tokensBefore: number | null;
      tokensAfter: number | null;
    }
  /** Compacting failed and the conversation is as it was, with why where
      the agent says. */
  | { type: "compactFailed"; error: string | null }
  /** A review began, in the turn that just started: what is reviewed, in
      the agent's words, such as "uncommitted changes" or the instructions
      it was given. */
  | { type: "reviewStarted"; target: string }
  /** The review the agent wrote, just before its turn ends done. A review
      that was stopped or failed has none. */
  | { type: "reviewed"; review: string }
  /** How much of the context window the conversation takes, and how big
      the window is, in tokens, where the agent reports either. */
  | { type: "context"; used: number | null; size: number | null }
  /** The usage limits of the account the session runs under, whole, as the
      agent last reported them, with the plan where it names one. `agent`
      is the agent's id, as a start names it; the account is the
      session's, which the core does not name. Sent when the agent answers
      a read of them, once it is ready and after a turn once the last read
      is five minutes old, and when what it pushes during a turn changes
      them. A read gives every window and the plan, and a push moves only
      the windows it names: `readAt` is when the last read was taken, null
      before one, and `takenAt` when a figure last moved, so every figure
      was taken between the two, and the oldest is as old as `readAt`, or
      `takenAt` where no read was answered. Both are in seconds since the
      epoch. */
  | {
      type: "limits";
      agent: string;
      plan: string | null;
      windows: IntegratedLimitWindow[];
      readAt: number | null;
      takenAt: number;
    }
  /** The turn that ends next was refused by the account's own usage
      limit, as the agent itself names the refusal, and by nothing else.
      `window` is the window used up, null where it is none of those told
      apart, a spend cap among them; `resetsAt` is when it starts over, in
      seconds since the epoch, where the agent says. Sent just before the
      turn's end. */
  | { type: "limitReached"; window: IntegratedLimitWindow["kind"] | null; resetsAt: number | null }
  /** Something the agent says that is neither an error nor part of a
      turn. */
  | { type: "notice"; level: "info" | "warning"; message: string }
  /** Where signing in again to an MCP server the agent uses stands:
      `needed` until the user signs in with `integratedSignIn`, then
      `signingIn` while the page is out in the browser, and `done` or
      `failed`, with the agent's words why. `login` is the command that
      signs in from a terminal on the machine the agent runs on. */
  | {
      type: "mcpSignIn";
      server: string;
      state: "needed" | "signingIn" | "done" | "failed";
      error?: string;
      login?: string;
    }
  /** Streamed pieces left out because the window or its connection fell
      behind; the whole that follows each holds all of it. */
  | { type: "skipped"; pieces: number }
  /** A request to the model failed and the agent tries again; the turn
      goes on. */
  | {
      type: "retrying";
      message: string;
      attempt: number | null;
      attempts: number | null;
    }
  /** Sent on every change; the last one is the session's state. */
  | { type: "state"; state: IntegratedState }
  /** `notLoggedIn`: the user signs in with the agent in a terminal. */
  | {
      type: "error";
      kind: "notLoggedIn" | "agent" | "protocol" | "process";
      message: string;
    }
  /** The process is gone; nothing follows. */
  | { type: "ended"; code: number | null; clean: boolean; by?: By }
  /** The session went back to before `message`, a message of the user's:
      with `conversation`, the message and everything after it left the
      conversation; `files` are those put back as they were before it, none
      where only the conversation went back. Told on the session that goes
      on, after its `ready` where it was started again. */
  | { type: "rewound"; message: string; conversation: boolean; files: string[]; by?: By };

/** A computer connected to a machine's daemon: the id its app keeps and
    the computer's name. */
export interface By {
  client: string;
  label: string;
}

/** A computer connected to a machine's daemon, and since when, in
    milliseconds since the epoch. */
export interface Present extends By {
  since: number;
}

/** Which computers are connected to a machine, each time that changes. */
export interface ClientsNews {
  host: string;
  clients: Present[];
}

/** What a window says of a session or terminal it starts on another
    machine, for a window on another computer that did not start it. The
    app fills in the project. */
export interface About {
  project?: string;
  /** `integrated`, `terminal` for an agent in a terminal, or `shell`. */
  kind: "integrated" | "terminal" | "shell";
  agent?: HarnessId;
  /** The conversation's id, where it is known at the start. */
  id?: string | null;
  token?: string;
  startIn?: string | null;
  model?: string | null;
  account?: string | null;
  /** For a shell, the conversation of the session it was opened beside. */
  owner?: string | null;
}

/** A session or terminal a machine runs, with what its start said of it. */
export interface RunningEntry {
  id: string;
  kind: "integrated" | "pty";
  about: About | null;
  startedBy?: By;
  startedAt?: number;
  /** For a session, its conversation once its agent said it. */
  sessionId?: string | null;
}

/** An event with the session it belongs to. */
export type IntegratedEvent = IntegratedEventBody & { id: string };

/** What a window that comes to a session late, after a reload or as a
    second window, reads to catch up on what no transcript holds. It
    reflects every event that went out before it and none after, so a
    window that listens first and then asks for it misses nothing.

    `state` is the session's state and `turn` whether a turn runs;
    `settings` what it runs on and `efforts` those of the model it is on;
    `ready` the ready event as it went out, null before the agent was
    ready; `requests` the permissions and questions still waiting for an
    answer, each as it was asked; `messages` those sent and not yet taken
    into a turn, in the order sent, each as its first message event told
    it, with its text and images; `limits` the account's limits as the
    last limits event told them, null before one went out; `resumedAt`
    when this run of a conversation it resumed began, in milliseconds
    since the epoch, null for one it began, and absent from a core that
    does not say; `tasks` every subagent still at work, in the order they
    started, each as its start went out, absent from a core that does not
    say; `commands` every command of the user's that waits or runs, in
    the order sent, a running one with its output so far, absent from a
    core that does not say. */
export interface IntegratedSnapshot {
  state: IntegratedState;
  turn: boolean;
  settings: IntegratedRunsOn;
  efforts: string[];
  /** The agent's own settings as they now stand; absent from a core that
      does not say. */
  agentSettings?: AgentSetting[];
  ready: Extract<IntegratedEventBody, { type: "ready" }> | null;
  requests: Extract<IntegratedEventBody, { type: "permissionAsked" | "questionAsked" }>[];
  messages: Extract<IntegratedEventBody, { type: "message" }>[];
  limits: Extract<IntegratedEventBody, { type: "limits" }> | null;
  resumedAt?: number | null;
  tasks?: Extract<IntegratedEventBody, { type: "taskStarted" }>[];
  commands?: Extract<IntegratedEventBody, { type: "command" }>[];
  /** Where the session was started to compact, as on its start. */
  compactAt?: number | null;
  compactsAsSet?: boolean;
}

/** What a conversation said and did before a window took it up, read
    from where its agent keeps it: the events a session of it would have
    sent, in order, each with `at`, when it happened in milliseconds since
    the epoch, and on a turn's start the `model` it ran on where known.
    Long content is cut down and flagged. A last turn the agent's record
    gives no end is left open, as one that may still run. `cut` says the
    start of the conversation was left out, it being too long to hold. */
export interface IntegratedHistory {
  items: { at: number; model?: string; event: IntegratedEventBody }[];
  cut: boolean;
}

/** A message of the user's, and how far its session can go back to before
    it: `conversation` when the message and everything after it can leave
    the conversation, with `why` in plain words where they cannot; `files`
    when the agent kept the files as they were before it, which
    `integratedRewindPreview` says more of. */
export interface IntegratedPoint {
  message: string;
  conversation: boolean;
  files: boolean;
  why: string | null;
}

/** Where a session's conversation can go back to: every message of the
    user's in it as the agent keeps it now, oldest first. `why` says why
    none can, such as a thread kept by an older Codex, and the list is then
    empty. */
export interface IntegratedPoints {
  points: IntegratedPoint[];
  why: string | null;
}

/** What putting the files back as they were before a message would
    change: the files, each deleted where the agent made it since and
    restored where it changed it, with the host on their paths for a
    session elsewhere, and the lines that would come back and go. */
export interface IntegratedPreview {
  files: string[];
  insertions: number;
  deletions: number;
}

/** What going back, or undoing it, came to. `id` is the session that goes
    on, the same one or one started again, and `sessionId` its
    conversation's id: a new one where Claude Code went back to before the
    first message. `files` are the files put back. `fallback` says why a
    conversation that was to go back goes on whole instead, and `error` why
    no session could be started again, with `id` and `sessionId` null. */
export interface IntegratedWentBack {
  id: string | null;
  sessionId: string | null;
  files: string[];
  fallback: string | null;
  error: string | null;
}

/** Whose history `integratedHistory` reads: the session's conversation
    id, the project, the folder under it the session ran in, and the
    account's configuration directory. */
export interface IntegratedHistoryOptions extends HistoryOf {
  /** It goes on from its notes whatever its size and rest, as one does
      that goes on by itself once a usage limit resets. */
  always?: boolean;
  /** Its images come apart, each with a ref `historyImages` reads it by,
      where the core reads them so; an older core sends them whole. */
  imagesApart?: boolean;
}

/** A Codex profile of an account: a `<name>.config.toml` in its Codex
    home, with the model, effort and provider the file sets, where it sets
    them in a form a session is given. */
export interface NamedProfile {
  name: string;
  model: string | null;
  effort: string | null;
  provider: string | null;
  /** The keys of the file's settings a session is not given. */
  leftOut: string[];
}

/** The models a harness offers an account, in its list's order. */
export interface HarnessModels {
  models: { value: string; name: string | null; isDefault?: boolean; efforts?: string[] }[];
}

/** Whose usage limits `accountLimits` asks for: the agent's account whose
    configuration directory is given, or the agent's own, on the machine
    `project` is on. With `read` the machine reads them first where a read
    is due; without, it answers at once with what it holds. */
export interface AccountLimitsOptions {
  project: string;
  agent: HarnessId;
  configDir?: string;
  read: boolean;
  /** A session of the account worked since its figures were read, so they
      are read again sooner. */
  worked: boolean;
  /** A time, in seconds since the epoch, that figures read before say
      nothing of, as when a window has started over: they are read again
      where the newest is older. */
  since?: number;
  /** How many turns of the account's sessions this run of the window has
      seen end, never none, with `turnRun`, the id of the run. A count and
      no time, so that no clock of the window's is compared on the machine.
      A harness whose read would start a sign-in where the account has none
      is read only once a turn has ended, and after a read found none only
      once a known run tells a higher count. Neither is sent before a turn
      has ended, and a machine told neither waits on a turn. */
  turnEnds?: number;
  turnRun?: string;
  /** Answer where the account's reads stand beside its figures, as
      `LimitsTold`. A machine whose core is older answers the figures
      alone. */
  state?: boolean;
}

/** Why the last read of an account's limits came to nothing, as a kind the
    window words: `signedOut` the account has no login; `noPlan` its login
    reports no plan limits, as one with an API key does; `noFolder` its
    directory is not there; `missing` the agent is not on the PATH;
    `tooOld` the agent cannot answer the question; `unknown` it answered in
    a shape the core does not read; `late` it did not answer in time;
    `failed` anything else, with the agent's words where it gave some.
    `at` is when it failed, in seconds since the epoch. */
export type LimitsFailure = (
  | {
      kind: "signedOut" | "noPlan" | "noFolder" | "missing" | "tooOld" | "unknown" | "late";
    }
  | { kind: "failed"; words?: string }
) & { at: number };

/** Where the reads of an account's limits stand on its machine. Times are
    in seconds since the epoch. */
export interface LimitsState {
  /** A read of the account is under way, or waits for the one before it. */
  reading: boolean;
  /** The last read that failed, where none has worked since. */
  failure: LimitsFailure | null;
  /** When the next read is due after failed ones, where no turn is waited
      on. */
  nextReadAt: number | null;
  /** When a read by hand may next be made: a minute after the newest read
      ended. */
  refreshAt: number | null;
  /** `turn`: no read is made until a session of the account ends a turn in
      this run, since the read would start a sign-in without a login. */
  waits: "turn" | null;
}

/** An account's figures with where its reads stand. `refused` says why a
    read by hand was not made, where one was asked for: `reading` one is
    under way, `soon` the newest ended under a minute ago, `turn` the read
    waits on a turn. */
export interface LimitsTold {
  limits: Extract<IntegratedEventBody, { type: "limits" }> | null;
  state: LimitsState;
  refused?: "reading" | "soon" | "turn";
}

/** Whose limits `refreshLimits` reads now: as `AccountLimitsOptions` names
    the account and the turn. */
export interface RefreshLimitsOptions {
  project: string;
  agent: HarnessId;
  configDir?: string;
  turnEnds?: number;
  turnRun?: string;
}

/** A transition reported by an agent hook or session log, by session id:
    `prompt` (the user sent one), `stop` (the turn ended), `permission` (it
    is asking), `idle` (it has been waiting a while). */
export interface SessionEvent {
  sessionId: string;
  kind: "prompt" | "stop" | "delegated" | "failed" | "permission" | "idle";
  /** With a stop, the first line of what the agent last said; with a
      failed turn, the first line of the error it showed. */
  note?: string;
  /** With a stop, that the user cut the turn short. */
  cut?: boolean;
  /** With a failed turn, the agent's word for the error, such as
      `rate_limit` or `server_error`. */
  error?: string;
  /** With a stop, the commands left running in the background, by their
      descriptions. */
  background?: string[];
  /** The permission mode the agent runs in as the event fires, where its
      hooks say. */
  mode?: string;
  /** The model the agent's latest turn runs on, by its own id, where its
      log says: a terminal Codex's does. */
  model?: string;
}

/** A place in a file the agent asked to show, through the daemon's MCP
    tool: the file, absolute, a range of lines, a note, and where the agent
    runs, which says which project it is for. */
export interface ShowRequest {
  path: string;
  from: number;
  to: number;
  note: string | null;
  cwd: string;
  /** The token of the session the agent runs as, when its environment
      named one; from a plugin, the agent's own id for the session. */
  session: string | null;
  /** The checkout or worktree the file is in, which the viewer reads it
      from: another session's worktree as well as the agent's own. Absent
      from a plugin, and for a file in no repository. */
  root?: string | null;
}

/** A file whose diff the agent asked to open, absolute, with a note. */
export interface DiffRequest {
  path: string;
  note: string | null;
  cwd: string;
  session: string | null;
  /** The checkout or worktree the file is in, as for a show request. */
  root?: string | null;
  /** The commit or range `from..to` whose change to the file to show, in
      place of its uncommitted changes. */
  commit?: string | null;
}

/** A command the agent asked to have typed into a new terminal. */
export interface TerminalRequest {
  command: string;
  cwd: string;
  session: string | null;
}

/** A line the agent left for its session's row. */
export interface NotifyRequest {
  text: string;
  cwd: string;
  /** The token of the session the agent runs as, when its environment
      named one; from a plugin, the agent's own id for the session. */
  session: string | null;
}

/** A name a conversation's agent gave its own row, tidied by the core. */
export interface NameRequest {
  name: string;
  cwd: string;
  /** The token of the session the agent runs as. */
  session: string | null;
}

/** A conductor call the agent gave up on. */
export interface ConductCancel {
  /** The call, as the request named it. */
  id: string;
  cwd: string;
}

/** A computer carrying out a conductor's call on a machine put a question
    to the user for it, or has it answered: the calling session waits on
    the user there. */
export interface ConductAsking {
  id: string;
  asking: boolean;
  /** The client carrying the call out. */
  conductor: string;
  /** The token of the calling session. */
  session: string | null;
  host: string;
}

/** A call an agent made on one of the conductor's tools: what one session
    asks about the projects, the sessions, and the ones it starts. The
    window answers each one, by id, except a wait the agent gave up on.
    `prompt` is no tool of the agent's: the agent's prompt hook asks it as
    the user's message goes in, for what the sessions it started have done. */
export interface ConductRequest {
  /** What the answer is named after, unique to this call. */
  id: string;
  tool: "projects" | "sessions" | "start" | "send" | "stop" | "wait" | "read" | "take" | "prompt";
  arguments: Record<string, unknown>;
  /** Where the calling agent runs, which says which project it is in. */
  cwd: string;
  /** The token of the session the calling agent runs as, when its
      environment named one. */
  session: string | null;
  /** The client of a machine's daemon to carry it out, where several
      computers may: this window acts on it only where it names this
      app's client. */
  conductor?: string;
}

/** A call an agent made on one of the browser's tools: opening a tab,
    reading or driving its page, or closing it. The window answers every
    one, the same way it answers a conductor's call; the browser itself
    always opens on this machine. */
export interface BrowserRequest {
  /** What the answer is named after, unique to this call. */
  id: string;
  tool:
    | "browser_open"
    | "browser_tabs"
    | "browser_navigate"
    | "browser_snapshot"
    | "browser_click"
    | "browser_type"
    | "browser_console"
    | "browser_screenshot"
    | "browser_eval"
    | "browser_close";
  arguments: Record<string, unknown>;
  /** Where the calling agent runs, which says which project it is in. */
  cwd: string;
  /** The token of the session the calling agent runs as, when its
      environment named one. */
  session: string | null;
  /** The client of a machine's daemon to carry it out, where several
      computers may: this window acts on it only where it names this
      app's client. */
  conductor?: string;
}

/** A call an agent made on one of the settings tools: reading the
    workbench's own settings, or asking to change them. The window answers
    every one; a change is put to the user first. */
export interface SettingsRequest {
  /** What the answer is named after, unique to this call. */
  id: string;
  tool: "settings" | "settings_change" | "theme_save" | "styles_write" | "harness_save";
  arguments: Record<string, unknown>;
  /** Where the calling agent runs, which says which machine waits. */
  cwd: string;
  /** The token of the session the calling agent runs as, when its
      environment named one. */
  session: string | null;
  /** The client of a machine's daemon to carry it out, where several
      computers may: this window acts on it only where it names this
      app's client. */
  conductor?: string;
}

/** An agent's ask for a secret, which only the user can answer: the name
    it is held under, the agent's reason, and the session it is for. A
    name the session already holds is answered by the core and never
    reaches the window. */
export interface SecretRequest {
  /** What the answer is named after, unique to this ask. */
  id: string;
  /** An environment variable's name, such as `DB_PASSWORD`. */
  name: string;
  /** Why the agent asks, in its words, one line. */
  why: string;
  /** Where the asking agent runs, `chord://<machine>/...` on another machine. */
  cwd: string;
  /** The token of the session the secret is for. */
  session: string;
}

/** The names a session holds secrets under, sorted, after a give, a
    forget, or the session's secrets being dropped. Never a value. */
export interface SecretsChanged {
  session: string;
  names: string[];
}

/** A plugin as its manifest declares it, plus what is on and running. */
export interface PluginInfo {
  name: string;
  path: string;
  description: string;
  version: string;
  run: string[];
  /** The command that produces what `run` needs, empty when there is none. */
  build: string[];
  tools: string[];
  sections: string[];
  view: "wide" | "full" | null;
  /** The beginnings of the shell commands the plugin is told of when a
      session runs one. */
  commands: string[];
  /** The ids of the commands the plugin may put in the command palette,
      which are the user's to pick and not shell commands. */
  palette: string[];
  /** Which sessions the plugin may write a line to unasked: `heard`, the
      ones it heard from. A core that predates it leaves it out. */
  tells?: "heard" | null;
  /** What it writes to them, in the plugin's own words. */
  tellsWhy?: string | null;
  /** Whether the user allowed it to tell sessions, by turning it on while
      it declared `tells`. */
  tellsAllowed?: boolean;
  enabled: boolean;
  state: "off" | "building" | "starting" | "running" | "stopped" | "failed";
  detail: string | null;
  hello: {
    name: string;
    version: string;
    tools: unknown[];
    sections: unknown[];
    view: unknown | null;
  } | null;
}

/** A plugin source: a repository cloned, or a directory on the machine. */
export interface PluginSource {
  id: string;
  kind: "git" | "dir";
  location: string;
  reference: string | null;
  commit: string | null;
  newer: string | null;
  error: string | null;
  /** Whether the app's own list of sources names this one. */
  known: boolean;
  plugins: PluginInfo[];
}

export interface PluginStateEvent {
  source: string;
  name: string;
  state: PluginInfo["state"];
  detail: string | null;
  hello: PluginInfo["hello"];
}

/** One thing an action asks for before it runs: a line of text, or a
    choice among named options. */
export interface PluginField {
  id: string;
  label: string;
  kind: "text" | "choice";
  /** The options to choose among, for a choice. */
  options: { id: string; label: string }[] | null;
  placeholder: string | null;
}

/** Something a section's header or one of its rows offers to do. An action
    with fields is asked about in a dialog before it runs. */
export interface PluginAction {
  id: string;
  label: string;
  input: PluginField[] | null;
  /** The dialog's title in place of the label. A core that predates it
      leaves it out, as it does `run` and `help`. */
  title?: string | null;
  /** The dialog's button in place of Run. */
  run?: string | null;
  /** A line the dialog says under its title. */
  help?: string | null;
}

/** A line in a plugin's section: what it is, how it is doing, and what can
    be done to it. */
export interface PluginRow {
  id: string;
  label: string;
  detail: string | null;
  state: "ok" | "busy" | "waiting" | "failed" | null;
  actions: PluginAction[] | null;
  /** The action Enter or a click on the row runs, by id. */
  default: string | null;
  /** What the row opens to show, line by line. A row with none does not
      open, and a core that predates facts leaves them out. */
  facts?: PluginFact[];
}

/** A line a row opens to show: a name, what it says, how it is doing. */
export interface PluginFact {
  label: string;
  text: string | null;
  state: "ok" | "busy" | "waiting" | "failed" | null;
}

/** A section's rows for one project, as the plugin has them now. No rows
    means the section is gone for that project. */
export interface PluginSectionEvent {
  source: string;
  plugin: string;
  section: string;
  title: string;
  /** A short line beside the title, the branch and its standing say. */
  detail: string | null;
  project: string;
  /** The token of the one session the section is for, or null for one
      the whole project shares. */
  session: string | null;
  rows: PluginRow[];
  actions: PluginAction[];
  /** Whether the section starts folded inside its plugin's fold. */
  folded: boolean;
  /** Where the section stands among the ones its plugin declared. */
  order: number;
}

/** A plugin's notification that names no session: one line of text, for
    a project open here, and what its page is to be handed on a click. */
export interface PluginNotifyEvent {
  source: string;
  plugin: string;
  project: string;
  text: string;
  target: string | null;
}

/** What went wrong when an action or a palette command ran, for the
    plugin's sections to say. */
export interface PluginNoticeEvent {
  source: string;
  plugin: string;
  text: string;
  /** The label of the palette command the notice is about, when it is. */
  command?: string;
}

/** One command a plugin puts in the palette. */
export interface PluginPaletteCommand {
  id: string;
  label: string;
}

/** A plugin's commands for the palette in one project; none is the
    plugin's commands gone from it. */
export interface PluginPaletteEvent {
  source: string;
  plugin: string;
  project: string;
  commands: PluginPaletteCommand[];
}

/** A plugin's palette command, picked for a project. */
export interface PluginPalettePickRequest {
  source: string;
  plugin: string;
  command: string;
  project: string;
  /** The token of the session on screen, when it is the project's. */
  session?: string | null;
}

/** An action taken on a section's header or on one of its rows. */
export interface PluginActionRequest {
  source: string;
  plugin: string;
  section: string;
  action: string;
  row: string | null;
  input: Record<string, string>;
  project: string;
  /** The token of the session whose section the action is on. */
  session?: string | null;
}

/** The icons a plugin may put on a session's row. */
export type PluginMarkIcon =
  | "pull-request"
  | "branch"
  | "issue"
  | "check"
  | "comment"
  | "watch"
  | "dot";

/** A plugin's mark on a session's row, or its mark gone when the icon is
    null. One per plugin per session. */
export interface PluginMarkEvent {
  source: string;
  plugin: string;
  project: string;
  /** The session's token. */
  session: string;
  icon: PluginMarkIcon | null;
  count: number | null;
  state: "ok" | "busy" | "waiting" | "failed" | null;
  /** What the mark stands for, said on hover and to a screen reader. */
  label: string | null;
  /** A word or two drawn after the icon in place of the count. A core
      that predates it leaves it out. */
  word?: string | null;
}

/** Whether an enabled plugin listens for commands, told when it changes. */
export interface PluginHearsEvent {
  hears: boolean;
}

/** A web address a plugin asked to open while one of its actions ran. */
export interface PluginOpenUrlEvent {
  source: string;
  plugin: string;
  project: string;
  url: string;
}

/** A plugin asks to start a session, in answer to something the user did
    in it: the window asks the user before anything starts. `request` is
    what the start names when the user allows it; `name` is one line of
    the plugin's text, and `prompt` the plugin's text as it is. `purpose`
    is what the session is for, `review` or none; `agent` the title of the
    agent the plugin suggests it start as, on one line. */
export interface PluginStartEvent {
  source: string;
  plugin: string;
  project: string;
  request: string;
  prompt: string;
  name: string | null;
  worktree: boolean;
  purpose: "review" | null;
  agent: string | null;
}

/** A plugin sends a line to a session it started, in answer to something
    the user did in it. `session` is the agent's id it was told, and
    `started` the request of the plugin's start the session is; what came
    of it goes back with `pluginSent` under `request`. */
export interface PluginSendEvent {
  source: string;
  plugin: string;
  project: string;
  request: string;
  started: string;
  session: string;
  text: string;
}

/** What came of a plugin's line: the session has it, the session can no
    longer come back to have it, or the window would not give it. */
export type PluginSentOutcome = "delivered" | "gone" | "refused";

/** What a session is called now, which session started it, by the agent's
    id it goes by now, and which it goes on from, for the plugins. */
export interface SessionNews {
  id: string;
  /** What its row reads as, null while nothing names it. */
  name: string | null;
  /** The session that started it. Absent, what was said before stands. */
  starter?: string;
  /** The session it goes on from the notes of. Absent, what was said
      before stands. */
  continues?: string;
  /** Where it ran, for one that has ended. */
  ended?: {
    cwd: string;
    /** Whether `cwd` is a worktree made for that session. */
    madeWorktree?: boolean;
  };
}

/** A plugin tells a session it heard from a line, unasked. `session` is
    the agent's id the plugin names it by, and `project` where it was
    heard; what came of it goes back with `pluginTold` under `request`. */
export interface PluginTellEvent {
  source: string;
  plugin: string;
  project: string;
  request: string;
  session: string;
  text: string;
}

/** What came of a plugin's tell: the session has it, sent or queued; the
    window holds it for a busy terminal, and says `delivered` or `dropped`
    later; the session cannot take it now; it will not come back; or the
    window would not give it. */
export type PluginToldOutcome = "delivered" | "held" | "dropped" | "away" | "gone" | "refused";

/** A plugin that tells sessions heard from one just now: it ran a command
    the plugin hears, called one of its tools, or had one of its actions run
    on its section. `session` is the agent's id. */
export interface PluginHeardEvent {
  source: string;
  plugin: string;
  project: string;
  session: string;
}

/** A plugin's own page for a project, as the changes pane's viewer shows
    it. The width says how much room it wants; no html at all means the
    page is gone, and `open` means show it now. */
export interface PluginViewEvent {
  source: string;
  plugin: string;
  project: string;
  width: "wide" | "full";
  html: string;
  open: boolean;
}

/** A message from a plugin for its page, while the page is open. */
export interface PluginViewDataEvent {
  source: string;
  plugin: string;
  project: string;
  data: unknown;
}

/** A message from a plugin's page for the plugin. `acted` says the user
    clicked or typed in the page to send it, which lets the plugin answer
    it as it answers an action. */
export interface PluginViewMessageRequest {
  source: string;
  plugin: string;
  project: string;
  payload: unknown;
  acted?: boolean;
}

/** A worktree under a project's own, as the orchestrator's starts leave
    them: where it is, its branch, and whether it can go. */
export interface Worktree {
  path: string;
  name: string;
  branch: string;
  /** The branch has nothing the project's own branch lacks. */
  merged: boolean;
  /** Uncommitted work in the tree, which is a reason to keep it. */
  dirty: boolean;
}

/** A process running under a session's or a shell's own. */
export interface Process {
  pid: number;
  parent: number;
  name: string;
  command: string;
  /** Share of one CPU, in percent, since the reading before. */
  cpu: number;
  /** Resident memory, in bytes. */
  memory: number;
  /** When it started, in seconds since the epoch. */
  started: number;
}

/** What the user is looking at, as put on record for the agent's tools.
    Paths are as the project's machine sees them. */
export interface Selection {
  project: string;
  file: string | null;
  view: "diff" | "file" | null;
  from: number | null;
  to: number | null;
  media: { files: string[]; caption: string | null } | null;
}

/** Media the agent asked to present: files, absolute, in the order to look
    at them, a caption, and where the agent runs. */
export interface PresentRequest {
  files: string[];
  caption: string | null;
  cwd: string;
  /** The token of the session the agent runs as, when its environment
      named one; from a plugin, the agent's own id for the session. */
  session: string | null;
}

/** An image or a PDF, read where it is and encoded for the window. */
export interface Media {
  mime: string;
  /** Base64. */
  data: string;
  size: number;
}

/** A file a presented page names that it could load anyhow, as the core
    says: the path relative to the page's folder, `..` for each folder
    above, and why it still may not be loaded, null when it may. */
export interface AnyhowFile {
  file: string;
  refused: string | null;
}

export interface FileInfo {
  size: number;
  dir: boolean;
}

export interface SessionIdentified {
  ptyId: string;
  sessionId: string;
  title: string | null;
}

/** A plain shell for the terminal panel: the user's own, started in the
    project directory with the same environment the agent gets. */
export interface ShellOptions {
  project: string;
  cols: number;
  rows: number;
  /** What another computer's window needs to show it. */
  about?: About;
}

/** Directories under a path on a machine, each with the host on, so any
    of them opens as it is. */
export interface RemoteDirs {
  path: string;
  dirs: { name: string; path: string }[];
}

/** Where the relay stands for the account this machine is signed in to.
    `off`, `blocked`, `upgrade` and `unavailable` are what the account says;
    `waiting` is a try that failed and is tried again. */
export type RelayStanding = {
  state:
    | "starting"
    | "signed_out"
    | "off"
    | "blocked"
    | "upgrade"
    | "unavailable"
    | "connecting"
    | "connected"
    | "waiting";
  detail?: string;
};

/** One of the account's other machines, as the machine picker lists it. */
export interface RelayMachine {
  /** Its device id, which opens it. */
  device: string;
  /** The machine id it last said it is, where it has said: a project
      there has a path that starts with `chord://<machine>`. */
  machine: string | null;
  /** Its name from the device list, none when its label does not open. */
  name: string | null;
  platform: string;
  /** `online`, `update` (its Chord is too old for this app), `app_update`
      (this app is too old for it), `asleep` (it said it was going to
      sleep), `offline`, or `closed` (it does not let itself be opened). */
  state: "online" | "update" | "app_update" | "asleep" | "offline" | "closed";
  /** Whether choosing it opens it. */
  choosable: boolean;
  chordVersion: string;
  /** When the account last saw it, or when it said it was going to
      sleep where that is later, in seconds. */
  lastSeen: number;
}

export interface RelayMachines {
  relay: RelayStanding;
  /** None while the relay is not connected. */
  machines: RelayMachine[];
}

/** Whether the account's other machines may open this desktop, and which
    are attached to it now. */
export interface HostingState {
  open: boolean;
  /** The machine is kept awake while another is attached. */
  keepAwake: boolean;
  /** It is held awake now. */
  heldAwake: boolean;
  attached: {
    /** The device id of the machine attached. */
    device: string;
    /** How many sessions it has open here. */
    sessions: number;
    /** When it was first seen attached, in seconds. */
    since: number;
  }[];
}

/** Where a host's connection stands, as the app says each time it moves.
    Ids carry the host. */
export type RemoteState =
  | {
      host: string;
      state: "reconnecting";
      /** The sessions there go on without the connection. */
      kept: boolean;
      /** The tries that failed so far. */
      tries: number;
      /** A try is under way. */
      trying: boolean;
      /** Milliseconds to the next try, or null. */
      nextIn: number | null;
      /** This machine is on no network; the next try is when it is. */
      offline: boolean;
      reason?: string;
    }
  | { host: string; state: "disconnected" }
  | {
      host: string;
      state: "connected";
      /** Everything missed was sent. */
      resumed: boolean;
      /** What runs there, where everything missed could not be sent. */
      sessions?: {
        integrated: { id: string; sessionId: string | null }[];
        stopped: { id: string; kind: "integrated" | "pty"; limit: number }[];
      };
      /** The ptys shown here that are gone. */
      ended: string[];
    };

/** What an opening of a host heard of the daemon there, accepted or
    refused, as `remote_daemon` says it. */
export interface RemoteDaemon {
  host: string;
  /** The daemon's own build. */
  version: string;
  /** A newer build on the machine's disk, which the daemon there, busy
      with sessions, has not stepped aside for; or null. */
  waiting: string | null;
  /** How the daemon was put there: `brew` for Homebrew, `relay` for a
      build that hosts over the relay and updates itself, `script` for
      anything else, null where it did not say, as a desktop does. */
  installed: "brew" | "script" | "relay" | null;
  /** The side to update where the two speak nothing in common: the
      daemon, too old for this app, or this app, too old for it. */
  refused: "daemon" | "app" | null;
  /** What a daemon that refused runs, where a newer build waits. */
  running: { integrated: number; ptys: number } | null;
  /** Whether the opening asked for the daemon to be restarted. An app
      from before it says nothing. */
  restarted?: boolean;
  /** When, in milliseconds since the epoch. */
  at: number;
}

/** The size a terminal on a machine runs at, and the computer whose
    window it is sized for. */
export interface PtySize {
  cols: number;
  rows: number;
  by: By;
}

/** A terminal on a machine was sized for a window, by its pty id. */
export interface PtySized extends PtySize {
  id: string;
}

/** The machine stopped a session or closed a terminal after its idle
    limit with no window attached. */
export interface IdleStopped {
  id: string;
  kind: "integrated" | "pty";
  /** The limit, in seconds. */
  limit: number;
}

/** Why a project has no identity for syncing across machines. */
export type ProjectIdentityWhy = "noRemote" | "multipleRemotes" | "localRemote" | "unsupportedPath" | "unsupportedRemotePath";

/** A project's structured identity across machines: its normalised git remote
    and optional POSIX subpath when opened inside a subfolder. */
export interface ProjectIdentity {
  remote: string;
  subpath?: string | null;
}

export interface ProjectInfo {
  path: string;
  name: string;
  repository: string | null;
  isGit: boolean;
  /** The branch checked out, short; null outside a repository and on a
      detached HEAD. */
  branch?: string | null;
  /** The project's structured identity across machines: its normalised git
      remote, and the folder's path from the repository root when it is a
      subfolder. */
  identity?: ProjectIdentity | null;
  /** Why `identity` is null when the project cannot sync across machines. */
  identityWhy?: ProjectIdentityWhy | null;
}

/** What a review looks at: the changes not committed, the branch against a
    base branch, one commit, with its subject as the title the agent shows,
    or whatever the user's words say. */
export type ReviewTarget =
  | { type: "uncommittedChanges" }
  | { type: "baseBranch"; branch: string }
  | { type: "commit"; sha: string; title?: string | null }
  | { type: "custom"; instructions: string };

/** What a repository offers to review against. */
export interface ReviewTargets {
  /** The branch checked out, null for a detached head or no repository. */
  branch: string | null;
  /** The default branch: the one the remote's HEAD names, else local main
      or master; null where none. */
  defaultBranch: string | null;
  /** Local branches other than the current one, the default first, then by
      newest commit; `ahead` is how many commits the current branch has that
      the branch has not. */
  branches: { name: string; ahead: number }[];
  /** The current branch's recent commits, newest first, at most 50: the
      full sha, the subject, and the commit time in seconds since the
      epoch. */
  commits: { sha: string; subject: string; time: number }[];
}

/** Changes the diff view shows in place of the working tree's: a
    branch's merge base with the head against the working tree and index,
    as `git diff <merge base>` reads them, or one commit's own, against its
    first parent. */
export type GitRange =
  | { type: "base"; branch: string }
  | { type: "commit"; sha: string }
  | { type: "between"; from: string; to: string };

export interface ChangedFile {
  path: string;
  status: string;
  add: number;
  del: number;
  binary: boolean;
}

/** One part of the file tree's read: every entry, or what changed since the
    version the window named. The same version back means nothing did. */
export interface TreePart<T> {
  version: number;
  full: T[] | null;
  /** New entries, and changed ones that take the place of the entry with
      their path. */
  added: T[];
  removed: string[];
}

export interface TreeRead {
  status: TreePart<ChangedFile>;
  /** Null unless the listing was asked for. */
  files: TreePart<string> | null;
}

export interface DiffLine {
  kind: "hunk" | "add" | "del" | "ctx";
  text: string;
  old: number | null;
  new: number | null;
}

export interface FileDiff {
  lines: DiffLine[];
  binary: boolean;
  truncated: boolean;
}

export interface GrepHit {
  path: string;
  /** One-based, as editors count. */
  line: number;
  text: string;
}

export interface GrepResult {
  hits: GrepHit[];
  /** True when there were more than the core's cap and the rest were dropped. */
  truncated: boolean;
}

export interface FileContent {
  lines: string[];
  binary: boolean;
  truncated: boolean;
}

/** A file of the working tree as the editor reads it: its exact text, and
    a stamp that names that exact content. Two reads of the same bytes give
    the same stamp. */
export interface FileText {
  text: string;
  stamp: string;
}

/** What a write did. Not written means the disk did not hold what the
    write expected; `stamp` then names what it does hold, or is null for
    nothing there. */
export interface FileWritten {
  written: boolean;
  stamp: string | null;
}

export interface Transcript {
  /** The Claude Code session id, which is what `claude --resume` takes. */
  id: string;
  /** Seconds since the epoch. */
  modified: number;
  /** Seconds since the epoch of the last entry the user or the agent
      wrote: when the session was last used, which the file's write time is
      not, since a resume or a quit writes to it too. Absent when the core
      does not say, which reads as `modified`. */
  active?: number | null;
  size: number;
  /** Absent when the transcript format moved: a missing title, not an error. */
  title: string | null;
  /** Where the session ran when that is not the project itself: a worktree
      under it, which is where it resumes. */
  cwd?: string | null;
}

export interface HookStatus {
  installed: boolean;
  /** Installed, with something the next install brings up to date. A core
      from before it says nothing of it. */
  outdated?: boolean;
  /** Installed where Codex does not yet trust a hook Chord wrote, so it
      does not run it. Such hooks are outdated as well. A core from before
      it says nothing of it. */
  untrusted?: boolean;
  settings: string;
  events: string;
}

export interface SessionEnded {
  id: string;
  code: number | null;
  clean: boolean;
}

/** How a pty ended, as its machine still keeps it. */
export type PtyEnd = Omit<SessionEnded, "id">;

/** A file drag over the window, in CSS pixels from the webview's top left. */
export type FileDrag =
  | { type: "over"; x: number; y: number }
  | { type: "drop"; paths: string[]; x: number; y: number }
  | { type: "leave" };

/** Whose a browser tab is: the session it was opened for, by the window's
    key for it, or the project on screen when it was opened by hand with no
    session selected. */
export type BrowserOwner =
  | { kind: "session"; key: string }
  | { kind: "project"; path: string };

/** A tab of the embedded browser, as the native layer keeps it. */
export interface BrowserTab {
  id: number;
  /** The current url, updated as navigation happens. `about:blank` is a
      new tab, drawn by the frontend rather than the native view. */
  url: string;
  title: string;
  /** The url the tab was opened with; null for a tab opened empty, as a
      new tab. */
  home: string | null;
  opener: { kind: "user" } | { kind: "agent" };
  owner: BrowserOwner;
  /** The tab in front among its owner's. */
  front: boolean;
  loading: boolean;
  canGoBack: boolean;
  canGoForward: boolean;
  /** The last load failure, cleared as soon as a navigation starts. */
  error: string | null;
}

/** The embedded browser's tabs, every owner's, and which one is active. */
export interface BrowserSnapshot {
  /** Counts up with every snapshot the core takes, so one that arrives
      after a newer one can be told apart and dropped. */
  revision: number;
  tabs: BrowserTab[];
  /** The owner whose tabs are on screen. */
  owner: BrowserOwner | null;
  /** The front tab of that owner: the one whose native view is shown. */
  active: number | null;
}

/** One message a tab's page produced, as its console capture recorded it. */
export interface BrowserConsoleEntry {
  level: string;
  text: string;
  /** Milliseconds since the epoch. */
  time: number;
  url: string;
}

/** A key chord the app claims, the shape the keymap keeps them in: the
    platform modifier is implied, and only Shift and Alt can join it. */
export interface KeyChord {
  key: string;
  shift: boolean;
  alt: boolean;
}

/** A key chord as the settings file holds it: one step, or a sequence as
    its first step and the step that follows it, with no key of its own. */
export type StoredKeyChord =
  | KeyChord
  | { first: KeyChord & { ctrl?: boolean }; then: KeyChord & { modifier?: boolean } };

/** The spans a past session may stay listed for. */
export type PastSessions = "forever" | "month" | "week" | "day";

/** How long a project goes unused before the sessions pane folds it under
    Inactive. Never keeps every project in the list. */
export type InactiveAfter = "day" | "week" | "month" | "never";

/** One of the user's own agents: a title, a description whose first line
    says what it does, and what it runs on. A model or an effort that is
    null leaves the session's own. */
export interface OwnAgent {
  /** The title a shipped agent the user changed ships under. */
  shipped?: string;
  title: string;
  description: string;
  model: { harness: HarnessId; model: string } | null;
  effort: string | null;
  readsOnly: boolean;
}

/** An agent the user installed for a harness, read where the harness keeps
    it and never written. `harness` is the harness it was read for, and
    `source` the place it was read from as the core names it, `project`
    for the place the list calls the project's own. `text` is how it
    works, and `path` the file it came from. One that `runsAsItself` is
    started by its harness as that agent, with its own tools, servers and
    model, and a session is told none of it; any other is told to a session
    as the user's own agents are. Absent from a core that does not say. */
export interface InstalledAgent {
  source: string;
  harness: HarnessId;
  name: string;
  description: string;
  model: string | null;
  effort: string | null;
  readsOnly: boolean;
  text: string;
  path: string;
  runsAsItself?: boolean;
}

/** A harness and model a team's member runs on. */
export interface TeamModel {
  harness: string;
  model: string;
}

/** One of a team's agents, by its title. */
export interface TeamMember {
  agent: string;
  /** The harnesses and models it runs on, in order of choice. */
  models?: TeamModel[];
}

/** When a gate's agent approves: the plan before building, or the change
    before handing over. */
export type GateWhen = "plan" | "change";

/** A gate of a team: `who`, one of its agents, approves the plan or the
    change, when the work touches `touches` where given. */
export interface TeamGate {
  who: string;
  when: GateWhen;
  touches?: string[];
  /** How many times it asks for changes before it waits for the user, in
      place of the team's. A file may hold a value that is not a whole
      number from 1 to 10, which is kept and not used. */
  rounds?: number;
}

/** Who leads a team's run: an optional agent by title, and optional models
    in order of choice. Missing agent is a plain session. */
export interface TeamLead {
  agent?: string;
  models?: TeamModel[];
}

/** A team a lead may be started with. */
export interface Team {
  name: string;
  /** The lead's agent and models, where set. */
  lead?: TeamLead;
  /** The member who plans, by title; missing means the lead. */
  plan?: string;
  /** The member who builds, by title; missing means the lead. */
  build?: string;
  members: TeamMember[];
  gates: TeamGate[];
  /** How many times each gate that sets none asks for changes before it
      waits for the user; missing, 3. A file may hold a value that is not
      a whole number from 1 to 10, which is kept and not used. */
  rounds?: number;
}

/** A run as it began, with its lead's token. */
export interface Run {
  lead: string;
  team: Team;
  folder: string;
  /** The commit the folder was at; null before its first commit. */
  base: string | null;
  /** Seconds since the epoch. */
  at: number;
}

/** A session the lead started in a run, as one of the team's agents. */
export interface RunMember {
  token: string;
  agent: string;
  /** The harness's id for the session, once known. */
  session?: string | null;
}

/** A gate of a run: one of the team's, or one the lead added. */
export interface RunGate {
  /** Its place in the run, from 1: what a waiver names it by. */
  id: number;
  who: string;
  when: GateWhen;
  touches: string[] | null;
  /** How many times it may ask for changes before it waits for the user. */
  rounds: number;
  added: boolean;
}

/** One version of a run's plan. */
export interface RunPlan {
  version: number;
  text: string;
  paths: string[];
  hash: string;
  at: number;
}

/** A verdict a member gave on a gate. */
export interface RunVerdict {
  id: number;
  gate: number;
  /** The token of the session that gave it. */
  token: string;
  agent: string;
  /** The version of the agent it ran as, where it is one of the user's. */
  agentVersion: string | null;
  /** The hash of the plan or the tree it was given on. */
  on: string;
  plan: number | null;
  folder: string | null;
  /** The commit the change it was given on counted from. */
  base: string | null;
  brief: string;
  approved: boolean;
  findings: string;
  /** What an approval leaves to fix that needs no second look; empty for
      none and for asking for changes. */
  followUps: string;
  /** The folder's tree when it was given on the change, kept in the
      repository's objects for a diff from it later; null for the plan. */
  tree: string | null;
  at: number;
}

/** The user's waiver of a gate, for the plan or the change it judged when
    the waiver was given. */
export interface RunWaiver {
  gate: number;
  reason: string;
  at: number;
}

/** The user's allowance of another round of a gate that waited for them,
    on the plan, or in one folder of the change. */
export interface RunAllowance {
  gate: number;
  folder: string | null;
  at: number;
}

/** What the window showed of a run when the user waived one of its gates:
    the plan's hash, and in each folder, the change, null where it could not
    be read, with the commit it counts from. The core refuses the waiver
    when the run moved on from it. */
export interface RunSeen {
  plan: string | null;
  changes: { folder: string; change: string | null; base: string | null }[];
}

/** The lead's record that it handed the work over, with what it handed
    over in one line. */
export interface RunHandOver {
  line: string;
  at: number;
}

/** The lead's keep of an approval that went out of date in one place, for
    the change there as it was kept. */
export interface RunKeep {
  id: number;
  gate: number;
  /** The approving verdict kept: the last the gate was given there. */
  verdict: number;
  /** The token of the session that kept it, the run's lead. */
  token: string;
  folder: string;
  /** The hash of the change it was kept for. */
  on: string;
  base: string | null;
  reason: string;
  at: number;
}

/** Kept is an approval given on an earlier change that the lead kept for
    this one. */
export type GateStanding = "waiting" | "approved" | "kept" | "outOfDate" | "waived" | "notNeeded";

/** A reading of the core's that may have failed, with why. */
export type Reading<T> = { ok: T } | { error: string };

/** A folder a run's work is in, as it stands now. */
export interface RunPlace {
  folder: string;
  /** The commit the change there counts from. */
  base: string | null;
  /** The commit the base moves on from after a rebase on main. */
  start: string | null;
  /** The tree of the commit the folder's branch is on. */
  head: string | null;
  tree: Reading<string>;
  /** The hash of the lines the change adds and removes, which an approval
      names. */
  change: Reading<string>;
  /** The paths changed there since the base. */
  changed: Reading<string[]>;
  /** Whether something changed there and all of it is in the default
      branch of the remote the folder follows, so no gate judges it. */
  merged: boolean;
}

/** A gate as it stands now. */
export interface RunGateState {
  gate: RunGate;
  /** Waiting and out of date hold; the others do not. */
  standing: GateStanding;
  /** How many times it asked for changes: to the plan, or to the change
      in the folder it asked most in, which is what its rounds count. */
  asks: number;
  /** Whether it holds only where it asked as many times as its rounds
      and the rounds the user allowed past them, on the plan or in every
      folder it holds in, so it waits for the user, who allows another
      round or waives it. */
  atLimit: boolean;
  /** How many rounds the user allowed past its rounds: on the plan, or in
      the folder it allowed most in. A core from before allowances sends
      none. */
  allowed?: number;
  /** When the latest of the allowances that count in `allowed` was
      given, null while none counts. A core from before sends none. */
  allowedAt?: number | null;
  /** The user's allowances of another round, the earliest first. */
  allowances?: RunAllowance[];
  /** The line that says why it stands as it does. */
  reason: string;
  verdict: RunVerdict | null;
  /** The user's waiver. A gate it no longer covers, as the plan or the
      change moved on or another folder joined, stands as its verdicts
      have it, waiting or out of date. */
  waiver: RunWaiver | null;
  /** The lead's keep in the first place it stands kept in. */
  kept: RunKeep | null;
  /** How a gate on the change stands in each place it is judged in, how
      many times it asked for changes there, and whether it waits for the
      user there. */
  folders: { folder: string; standing: GateStanding; reason: string; asks: number; atLimit: boolean; allowed?: number }[];
}

/** A team's run as the window reads it. */
export interface RunState {
  run: Run;
  plan: RunPlan | null;
  /** The folders the run's work is in, the lead's first. */
  places: RunPlace[];
  /** The folders of members that are gone, left out of the places. */
  gone: string[];
  /** The paths the plan names and those changed in every place. */
  paths: string[];
  gates: RunGateState[];
  /** Missing from a machine whose Chord does not say. */
  members?: RunMember[];
  /** The lead's hand-over, while the work is what it handed over and no
      gate is open; missing from a machine whose Chord does not say. */
  handedOver?: RunHandOver | null;
  /** The run in one line: gates passed of how many, and while one holds,
      why. */
  line: string;
  buildingHeld: string | null;
  handingOverHeld: string | null;
  /** Why a push or a pull request is held while an approved change is
      not all committed. */
  uncommittedHeld: string | null;
  /** Whether every open gate waits for the user. */
  waitsForTheUser: boolean;
  /** How long the user's reason for a waiver may be, in characters. */
  reasonMost: number;
  /** The run holds its lead to reading only, which cannot be turned off in
      the lead's session until the run ends. Absent from a core that does
      not say, and holds nothing then. */
  leadReadsOnly?: boolean;
}

/** A problem the core finds with a team being edited. A quiet one is a
    hint, and does not keep the team from being saved. */
export interface TeamProblem {
  text: string;
  quiet: boolean;
  /** The step it is about, where it is about one: who plans or who
      builds, or an approval of the plan or of the change. */
  step?: "plan" | "build";
}

/** The user's preferences, one set per machine, kept by the core. */
export interface Settings {
  appearance: "system" | "light" | "dark";
  look: "modern" | "terminal";
  palette: string;
  terminalFont: "system" | "plex" | "jetbrains";
  interfaceFont: "system" | "plex" | "inter";
  /** The whole chord table, by action. Empty is the default preset. */
  keys: Record<string, StoredKeyChord>;
  hooks: { everywhere: boolean; overrides: Record<string, boolean> };
  /** The harnesses' logins kept apart, by name. The one every project runs
      under, or null for the harnesses' own directories, and the projects
      that say otherwise, each naming an account or null for the
      harnesses' own. */
  accounts: {
    list: Record<string, StoredAccount>;
    everywhere: string | null;
    overrides: Record<string, string | null>;
  };
  /** The workflows in the order they are shown, the name of the one new
      sessions start with (null is none), and the projects that choose
      another, each naming a workflow or null for none. */
  workflows: {
    list: Workflow[];
    default: string | null;
    overrides: Record<string, string | null>;
    /** The workflows in the file that are not used, carried as written. */
    unread?: UnreadWorkflow[];
  };
  /** The user's own agents, in the order they are kept. A file from
      before has none. */
  agents?: OwnAgent[];
  /** The teams the file holds that read, in the order the user keeps
      them. Missing for a file with no teams, whose leads are given the
      teams its workflows make. A team that does not read is in
      `unreadEntries` under the field "teams", at its place in the list,
      and is written back as it was. */
  teams?: Team[];
  /** What the file holds and the app does not use, each with the rule it
      breaks: an entry of the keys, the hooks, the accounts or the themes, a
      choice of account that names one, a value of a setting, or a field
      that is not a setting. The core writes it back as it was. */
  unreadEntries?: {
    /** The field of the file it is in, as the file spells it. */
    field: string;
    section: string;
    name: string;
    reason: string;
    /** The entry as the file holds it. */
    entry?: unknown;
    /** Where it stands in the field's list, for an entry of a list: one of
        the user's own agents, named by its title. */
    at?: number;
  }[];
  /** How long a past session stays listed under its project before it
      goes behind the fold with the rest of the history. */
  pastSessions: PastSessions;
  /** The harnesses whose sessions run integrated, drawn by the window; the
      others run in a terminal. Missing reads as none. */
  integrated?: HarnessId[];
  /** How long a project goes unused before it folds under Inactive. */
  inactiveAfter: InactiveAfter;
  /** The user's own themes, by name. A palette may name one. */
  themes: Record<
    string,
    {
      label: string;
      light: Record<string, string>;
      dark: Record<string, string>;
      shape: Record<string, string>;
    }
  >;
  /** The background each palette or theme keeps, by its name: one to three
      dots, each a hue and a chroma, a harmony, a strength and grain. A
      file from before backgrounds has none. */
  backgrounds?: Record<
    string,
    {
      dots: { hue: number; chroma: number }[];
      harmony: "single" | "complementary" | "analogous" | "triad" | "free";
      strength: number;
      grain: number;
    }
  >;
  /** How much of its background each palette or theme lets through the
      cards, from none at 0 to the most at 0.25, by its name. A file from
      before has none. */
  cards?: Record<string, number>;
  /** Whether the user's own stylesheet is laid over the app's. */
  userStyles: boolean;
  /** Whether a session that starts waiting for the user while the window
      is in the background says so with a system notification. */
  notifications: boolean;
  /** Whether it says so with a chime as well. */
  chime: boolean;
  /** Whether the user is asked before every session another session
      starts, one in the starter's own project included. A file from
      before has none, which reads as off. */
  askEveryStart: boolean;
  /** Whether sessions keep notes and a cold, large conversation goes on
      from them. A file from before has none, which reads as on. */
  notesOn: boolean;
  /** Whether agents, teams and their gates are offered at all. A file
      from before has none, which reads as on. */
  agentsOn: boolean;
  /** Whether the sessions pane leaves the layout and slides in over the
      panes from the window's left edge. A file from before has none,
      which reads as off. */
  compact?: boolean;
  /** The model, the effort and the permission mode the user last chose
      for each harness's sessions, by the harness's id, which a new
      session on that harness starts on. A file from before has none. */
  lastChosen?: Record<
    string,
    { model?: string; effort?: string; mode?: string; reviewer?: string; agentSettings?: AgentValues }
  >;
  /** Whether a new conversation goes on by itself once the usage limit
      that cut it short resets: the user's last choice on a conversation.
      A file from before has none, which reads as off. */
  autoResume?: boolean;
  /** Whether the editor wraps a long line at its edge. A file from
      before has none, which reads as off. */
  wordWrap?: boolean;
  /** The context, in tokens, at which the user's own Claude Code sessions
      compact, "none" for the agent's own limit, or null where the user
      never chose, which is the agent's own limit too. A file from before
      has none, which reads as null. */
  ownCompactAt?: number | "none" | null;
  /** The context, in tokens, at which a Claude Code session another
      session started compacts, "none" for the agent's own limit, or null
      where the user never chose, which is 300,000 tokens. A file from
      before has none, which reads as null. */
  startedCompactAt?: number | "none" | null;
}

/** The conversation a session is about to take up again. */
export interface GoingOnOptions {
  agent: HarnessId;
  project: string;
  cwd?: string;
  session: string;
  configDir?: string;
  token: string;
}

/** How a conversation is taken up again: its context in tokens and the
    seconds since its last request, where its transcript says, and whether
    it goes on fresh, cold and large as it is, from the briefing. `missing`
    says nothing is stored under its id, no transcript or rollout, and the
    briefing then holds the notes alone; a core that does not say is taken
    as finding it. */
export interface GoingOn {
  context: number | null;
  idle: number | null;
  goesOn: boolean;
  briefing: string | null;
  missing?: boolean;
}

/** What a session keeps in its notes: how many notes stand, whether it
    has a brief, how many items are open, and the path of their readable
    copy when one was asked for and there is anything to read. */
export interface NotesKept {
  standing: number;
  brief: boolean;
  open: number;
  page: string | null;
}

/** The event the core tells a new account overview by. */
export const ACCOUNT_CHANGED = "account_changed";

export { ACCOUNT_PAGES };

/** Whether the Chord account's keys are held on this machine. `notHere`
    is an account set up on another machine and not on this one; `none` an
    account with no keys yet; `gone` an account reset elsewhere; `unknown`
    an account not asked yet. */
export type AccountKeys = "unknown" | "held" | "notHere" | "none" | "gone";

/** Why the account's sync waits or stopped. */
export type AccountReason =
  | "offline"
  | "signInRanOut"
  | "removed"
  | "upgrade"
  | "newKeys"
  | "keysNotHeld"
  | "other";

/** A name both this machine and the account hold with different content,
    with both copies' fields as the record holds them. */
export interface AccountClash {
  kind: string;
  id: string;
  name: string;
  here: Record<string, unknown>;
  account: Record<string, unknown>;
}

/** Where the account's sync stands. `choosing` waits for the user: one
    choice for the single records' `kinds`, a keep for each clash. Times
    are milliseconds since the Unix epoch. */
export type AccountSync =
  | { state: "off" }
  | { state: "starting" }
  | { state: "choosing"; kinds: string[]; clashes: AccountClash[] }
  | { state: "running" }
  | { state: "waiting"; until: number; reason: AccountReason; error: string }
  | { state: "stopped"; reason: AccountReason | null; error: string | null };

/** A change from another machine waiting for the user's yes. `incoming` is
    null for a removal; for plugins it is the set turned on. */
export interface AccountWaiting {
  kind: string;
  id: string;
  name: string | null;
  from: string | null;
  fromLabel: string | null;
  at: number | null;
  incoming: Record<string, unknown> | null;
  here: Record<string, unknown> | null;
  changed: string[];
  digest: string;
}

/** A name made here and on another machine apart, merged by field. */
export interface AccountMet {
  kind: string;
  id: string;
  name: string;
}

/** A thing kept on this machine whose record was removed from the
    account without a removal this machine trusts. `at` is when it was
    found, in milliseconds. */
export interface AccountKeptCopy {
  kind: string;
  id: string;
  name: string;
  at: number;
}

/** A plugin on elsewhere and not installed here, offered to install by
    hand: from `location` when the account names a place this machine
    trusts, otherwise by id alone. */
export interface AccountOfferedPlugin {
  id: string;
  location: string | null;
  reference: string | null;
}

/** How a changed file of another machine's checkout differs from its
    commit. */
export type WorkMark = "added" | "changed" | "removed" | "staged";

/** How the work in a checkout of another machine stands, as its `work`
    record says. */
export interface WorkState {
  branch: string | null;
  head: string | null;
  /** The last commit of the branch's upstream as that machine knows it;
      null when the branch has none. */
  upstream: string | null;
  /** The repository there has a remote. */
  remote: boolean;
  /** It has a remote-tracking branch: some remote was fetched from. */
  fetched: boolean;
  /** Git failed to say how the files or the commits stand there. */
  unavailable: boolean;
  /** How many commits no remote branch has, at most 999; none are
      counted without a remote. */
  unpushed: number;
  /** How many files differ from the commit, and the first of them. */
  changed: { count: number; files: { path: string; mark: WorkMark }[] };
}

/** A session's brief, listed notes and open items, as they reached the
    account; times in seconds. */
export interface ElsewhereNotes {
  brief: { text: string; at: number } | null;
  notes: { id: number; title: string; summary: string; at: number }[];
  items: { id: number; text: string; at: number }[];
}

/** Why a file was held back from a work snapshot. */
export type LeftOutReason =
  | "neverCarry"
  | "projectNever"
  | "inCommit"
  | "ignored"
  | "tooLarge"
  | "snapshotLimit"
  | "lfs"
  | "unreadable"
  | "nestedRepo"
  | "scanLimit";

/** One file held back from a work snapshot. */
export interface LeftOutFile {
  path: string;
  reason: LeftOutReason;
  size?: number | null;
  pattern?: string | null;
}

/** What becomes of a session's uncommitted changes when its work is
    taken: left out, laid in staged, or made one more commit. */
export type TakeUncommitted = "leave" | "stage" | "commit";

/** A session's work taken into a new worktree of the starter's project. */
export interface TakenWork {
  /** The new branch, named after the session. */
  branch: string;
  /** The new worktree, absolute. */
  worktree: string;
  /** The branch the session's checkout is on. */
  sessionBranch: string | null;
  /** The commits on the new branch that no remote-tracking branch of the
      starter's has, oldest first, the first fifty. */
  commits: { id: string; subject: string }[];
  commitsMore: number;
  /** The files those commits change, and the uncommitted changes where
      they were laid in, the first fifty. */
  files: { path: string; mark: WorkMark }[];
  filesMore: number;
  /** What became of the uncommitted changes: "leave" as well when the
      session had none. */
  uncommitted: TakeUncommitted;
  /** The files the session had uncommitted, the first fifty. */
  uncommittedFiles: { path: string; mark: WorkMark }[];
  uncommittedMore: number;
  /** Files held back from the work, as a work snapshot holds them back. */
  leftOut: LeftOutFile[];
  leftOutMore: number;
}

/** What the account holds for a checkout's work snapshot. */
export interface WorkSnapshot {
  stream?: string | null;
  head?: string | null;
  /** When the snapshot was taken, in milliseconds. */
  at: number;
  /** Ciphertext size in bytes, or compressed bundle size when `tooLarge`. */
  size: number;
  /** True when unpushed commits and changed tracked files alone exceeded 64 MiB. */
  tooLarge: boolean;
  /** Named files held back from the snapshot. */
  leftOut: LeftOutFile[];
  /** Count of additional held-back files beyond `leftOut`. */
  leftOutMore: number;
}

/** One cloud copy (conversation or work snapshot) counted toward storage. */
export interface StoredStream {
  id: string;
  bytes: number;
  /** Seconds since the Unix epoch when it was last uploaded. */
  lastUpload: number;
  /** Seconds since the Unix epoch when it was removed, or null while held. */
  removedAt: number | null;
}

/** The account's Sessions storage usage, limits, retention and stream list. */
export interface AccountStorage {
  usedBytes: number;
  limitBytes: number;
  retentionDays: number | null;
  streams: StoredStream[];
}

/** A session of another of the user's machines, in a project that syncs. */
export interface ElsewhereSession {
  token: string;
  /** The `project` record id, which `AccountSyncedProject.id` matches. */
  project: string;
  title: string | null;
  /** The harness, by its id. */
  harness: string | null;
  harnessAccount: string | null;
  /** In milliseconds. */
  started: number | null;
  lastTurn: number | null;
  machineId: string;
  /** The machine's name, once the machines were listed. */
  machine: string | null;
  /** How its turn stands there: running now, cut off mid-turn when the
      machine went quiet inside a turn, or idle. */
  turn: "running" | "cutOff" | "idle";
  /** When the turn was said to start or end, and for a turn cut off
      when its machine was last seen, in milliseconds. */
  turnAt: number | null;
  work: WorkState | null;
  /** When the work was read there, in milliseconds. */
  workAt: number | null;
  /** The worktree's path from the project root; null for the project
      folder. */
  worktree: string | null;
  /** What the account holds for this checkout's work snapshot, if any. */
  snapshot?: WorkSnapshot | null;
  /** True when the snapshot's stream was removed from the account. */
  snapshotRemoved?: boolean;
  /** When the home machine first saw file changes after the snapshot was
      taken, in milliseconds. */
  workSince?: number | null;
  notes: ElsewhereNotes;
}

/** Where continued work goes: this checkout, or a new worktree named for
    the branch. */
export type ContinueDestination = "checkout" | "worktree";

/** What becomes of the session's branch here. */
export type ContinueReuse =
  | { how: "create" }
  | { how: "same" }
  | { how: "forward"; from: string }
  | { how: "beside"; wanted: string }
  | { how: "detached" };

export type CarryPlatform = "macos" | "linux" | "windows" | "unknown";

/** One check of another machine's session, each saying what continuing
    does about it. */
export type ContinueCheck =
  | { kind: "runningThere"; since: number | null }
  | { kind: "cutOff"; at: number | null; workAt: number | null }
  | { kind: "newerThere"; since: number; workAt: number | null }
  | { kind: "noProject" }
  | { kind: "noHarness"; harness: string | null }
  | { kind: "cannotCarry"; harness: string }
  | { kind: "notReadyHere"; harness: string }
  | { kind: "noAccount"; account: string }
  | { kind: "noConversation" }
  | { kind: "version"; from: string; here: string }
  | { kind: "acrossSystems"; from: CarryPlatform; to: CarryPlatform }
  /** The agent's word on placing the conversation here, read once it came. */
  | { kind: "placing"; harness: string }
  | {
      kind: "workGoes";
      into: ContinueDestination;
      folder: string;
      branch: string | null;
      reuse: ContinueReuse;
    }
  | { kind: "keepsChanges"; name: string }
  | { kind: "checkoutBusy" }
  | { kind: "leftOut"; files: LeftOutFile[]; more: number }
  | { kind: "workNotCarried"; why: ContinueNotCarried }
  | { kind: "noCommit" }
  | { kind: "recordUnreadable"; path: string };

/** Why the session's work is not in the account to carry. */
export type ContinueNotCarried = "tooLarge" | "heldBack" | "removed" | "none";

/** A check, how much it weighs and what the card says of it: `info`
    says what continuing does, `warn` lets it go ahead ("Continue
    anyway"), `refuse` stops it until dealt with. */
export type ContinueCheckLine = ContinueCheck & {
  level: "info" | "warn" | "refuse";
  text: string;
  /** The check and what it says, as one identity: a warning that changes
      has another. */
  id: string;
};

/** One place the work can go, as read now. */
export interface ContinuePlace {
  into: ContinueDestination;
  folder: string;
  branch: string | null;
  reuse: ContinueReuse;
  /** The checkout has changes of its own. */
  changesHere: boolean;
  /** A session here is in a turn in it, or git is in the middle of a
   * rebase, merge, cherry-pick, revert or bisect there. */
  busy: boolean;
}

/** The checks of another machine's session, for its card. */
export interface ContinueChecks {
  token: string;
  machineId: string;
  machine: string | null;
  harness: string | null;
  harnessAccount: string | null;
  /** The project's folder here, when this machine has it open. */
  project: string | null;
  /** Where the work goes: the place asked for, or this checkout when it
      is clean and idle and a new worktree otherwise. */
  into: ContinueDestination | null;
  places: ContinuePlace[];
  lines: ContinueCheckLine[];
  /** Nothing refuses. */
  canContinue: boolean;
  /** A warning stands. */
  warned: boolean;
  /** A run of continuing it here waits on the user: whether the account
      took this machine as its home could not be read. */
  unsure?: ContinueWaiting | null;
}

/** A run of continuing that waits on the user. */
export interface ContinueWaiting {
  reason: string;
  /** The checkout the work is laid in. */
  checkout: string;
  /** The branch this checkout's own changes were kept on. */
  kept: string | null;
  /** Nothing of it is undone yet, so it can still be claimed. */
  whole: boolean;
  /** Only letting it go is offered: its record could not be read back,
      or it is done and its record could not be removed. */
  onlyForget: boolean;
  /** The work went into a new worktree, which an undo removes. */
  worktree: boolean;
  /** The branch, or commit, the checkout was on before continuing, and
      is back on after an undo. */
  backOn: string | null;
}

/** A run of continuing that waits on the user, with what its card needs
    whether or not the account still lists the session. */
export interface ContinueWaitingRun {
  token: string;
  /** The project's folder here. */
  project: string | null;
  title: string | null;
  harness: string | null;
  harnessAccount: string | null;
  machineId: string | null;
  machine: string | null;
  waiting: ContinueWaiting;
}

/** What an undo of a run that waited did. */
export interface ContinueUndone {
  /** What could not be undone; null when all of it was. */
  left: string | null;
  /** The work had gone into a new worktree. */
  worktree: boolean;
  /** The branch, or commit, the checkout is back on. */
  backOn: string | null;
}

/** What the window chose on the card. */
export interface ContinueChoice {
  token: string;
  /** The project folders the window has open. */
  folders: string[];
  /** Where the work goes; null for where the checks put it. */
  into: ContinueDestination | null;
  /** Another harness account to continue under, by the name the user
      gave it. */
  account: string | null;
  /** The ids of the warnings the card showed and the user went on past;
      a warning standing now that is not among them refuses. */
  warnings: string[];
}

export type ContinueStep = "conversation" | "commits" | "files" | "placing" | "home";

/** One line of continuing's progress. `fetching` is a fetch from the
    project's remote, which may ask for a key. */
export interface ContinueProgress {
  token: string;
  step: ContinueStep;
  state: "started" | "fetching" | "done" | "failed" | "cancelled" | "undoing" | "undone";
  /** What the step holds once done: bytes of conversation, commits not
      pushed, files not committed. */
  count: number | null;
  /** The remote fetched from. */
  remote: string | null;
}

/** The session continued here: what resuming it needs. */
export interface Continued {
  token: string;
  harness: string;
  harnessAccount: string | null;
  /** The placed conversation: `conversation` is the harness's value to
      keep for the session, `session` the id to resume. */
  placed: { conversation: unknown; session: string; receipt: unknown };
  /** The folder the session resumes in. */
  folder: string;
  /** The project's folder here. */
  project: string;
  /** The checkout the work is in, and whether it is a new worktree. */
  checkout: string;
  worktree: boolean;
  branch: string | null;
  head: string | null;
  /** The branch this checkout's own changes were kept on. */
  kept: string | null;
  machineId: string;
  machine: string | null;
  unpushed: number;
  changed: number;
  /** When the work was taken there, in milliseconds. */
  workAt: number | null;
  leftOut: LeftOutFile[];
  leftOutMore: number;
  /** The work was not in the account; it went on from the branch tip. */
  workNotCarried: ContinueNotCarried | null;
  fromPlatform: CarryPlatform;
  projectRootThere: string | null;
}

/** How continuing ended. `left` names what could not be undone. */
export type ContinueOutcome =
  | ({ outcome: "continued" } & Continued)
  | { outcome: "refused"; lines: ContinueCheckLine[] }
  | { outcome: "failed"; step: ContinueStep; reason: string; left: string | null }
  | { outcome: "cancelled"; step: ContinueStep; left: string | null }
  | { outcome: "moved"; machineId: string; machine: string | null; left: string | null }
  /** Whether the account took this machine as the home could not be read:
      the work stays laid in `checkout` and the conversation placed, until
      `accountContinueClaim` or `accountContinueUndo`. */
  | ({ outcome: "unsure" } & ContinueWaiting);

/** One session this window holds, as the core is told of it so it can
    write the sessions of projects that sync to the account. */
export interface SessionSyncRow {
  token: string;
  project: string;
  title: string | null;
  harness: string;
  conversation: string | null;
  harnessAccount: string | null;
  started: number | null;
  lastTurn: number | null;
  running: boolean;
  cwd: string | null;
  /** The token of the session that started it, for one another session
      started. */
  starter: string | null;
}

/** A session the window holds, as it tells the core: what the account's
    sync writes, and what another device that follows it is told. */
export interface SessionHereRow extends SessionSyncRow {
  /** The id of its run while one is up: the pty's, or the integrated
      session's. */
  run: string | null;
  model: string | null;
  /** The permission mode it runs in, where it is known. */
  mode: string | null;
  unread: boolean;
  /** It runs in a terminal, not integrated. */
  terminal: boolean;
  /** What it waits on from the user. */
  waits: "question" | "permission" | null;
  /** The effort it runs at, where it is known. */
  effort: string | null;
  /** The Codex profile it runs under. */
  profile: string | null;
  /** Whether it starts reading only; null leaves it to the core. */
  readsOnly: boolean | null;
}

/** Another device marked the session `token` read as of its turn at
    `turn`, in milliseconds, or whatever its turn where null; `host` names
    the machine whose core said so, absent for this one. */
export interface SessionsHeldRead {
  token: string;
  turn?: number | null;
  host?: string;
}

/** What changed among the sessions a machine holds: each row that is new
    or differs, and the tokens of those that went; `host` names the machine
    whose core said so, absent for this one. */
export interface SessionsHeldChanges {
  rows: SessionHereRow[];
  gone: string[];
  host?: string;
}

/** A project known to the account's sync state. */
export interface AccountSyncedProject {
  id: string;
  identity: ProjectIdentity;
  display?: string;
  name: string;
  sync: boolean;
  never: string[];
}

/** The parts of what syncs, each with its switch. */
export type AccountSyncPart = "look" | "agentsAndPreferences" | "sessions";

/** Where a pairing this machine started stands. `joining` took the code
    and opened the sealed key, and this machine is registering; `failed`
    stopped after registering failed again and again. */
export type AccountJoiningStatus = "waiting" | "joining" | "mismatch" | "declined" | "expired" | "failed";

/** The pairing this machine started to join with: its code, as two groups
    of three digits while it waits, and when it runs out, in seconds since
    the Unix epoch. `error` says why a failed pairing stopped. */
export interface AccountJoining {
  status: AccountJoiningStatus;
  code: string | null;
  expires: number;
  error?: string | null;
}

/** A machine asking to join the account, waiting for an answer here.
    Times are seconds since the Unix epoch. */
export interface AccountRequest {
  pairing: string;
  platform: string;
  version: string;
  created: number;
  expires: number;
}

/** Where an answer given here to a machine asking to join stands.
    `waiting` is approved and not ended yet; `unverified` joined with a
    certificate that does not verify; `notMe` turned away here. */
export type AccountAnswerState = "waiting" | "joined" | "unverified" | "mismatch" | "declined" | "expired" | "notMe";

/** An answer given here, until dismissed. `label` is the new machine's
    name once it joined and was listed; `suggestNewKey` says that after
    Not me the machine may hold the account key all the same. */
export interface AccountAnswer {
  pairing: string;
  state: AccountAnswerState;
  label: string | null;
  suggestNewKey: boolean;
}

/** Where adding a phone stands. `open` shows the code; `request` is a
    phone that used it and waits; `adding` had Add pressed and the phone has
    yet to finish; `expired` is a code no phone used, `gone` a request that
    ended before Add, `unfinished` a phone that did not finish after it;
    `notMe` was turned away here; `unsupported` is an account service that
    takes no phones. */
export type AccountPhoneStatus =
  | "open"
  | "request"
  | "adding"
  | "added"
  | "expired"
  | "gone"
  | "unfinished"
  | "notMe"
  | "failed"
  | "unsupported";

/** The phone this machine adds to the account, until how it ended is
    dismissed. Times are seconds since the Unix epoch by this machine's
    clock. */
export interface AccountPhone {
  status: AccountPhoneStatus;
  /** What Add, Not me and Hide name. */
  pairing: string;
  /** The code to type, `HX4F 9KQ2`, and the QR code to scan, while open:
      `path` draws its dark modules in a square of `size` units with no
      quiet zone. */
  code: string | null;
  qr: { size: number; path: string } | null;
  expires: number;
  name: string | null;
  platform: string | null;
  version: string | null;
  /** The digits the phone shows too, `482 913`, while it asks. */
  digits: string | null;
  asked: number | null;
  /** The phone's id in the account, once added. */
  device: string | null;
  /** The phone may hold the account key and is not in the account. */
  suggestNewKey: boolean;
  error: string | null;
}

/** Why a typed account key was not taken. `shape` and `checksum` were
    caught on this machine, so nothing was sent. */
export type AccountKeyRefused = "shape" | "checksum" | "wrongKey" | "reset" | "pending";

/** What typing the account key did. */
export type AccountKeyJoin =
  | { result: "joined"; overview: AccountOverview }
  | { result: "refused"; why: AccountKeyRefused };

/** Why a machine gets no new key. `removedUnverified` is a removal this
    machine cannot verify. */
export type AccountLeftOut = "certificate" | "removed" | "removedUnverified" | "byUser";

/** One machine a new account key goes to or leaves out. `added` is the
    time in its certificate, in seconds since the Unix epoch. */
export interface AccountPlanMachine {
  id: string;
  label: string | null;
  added: number;
  current: boolean;
  leftOut: AccountLeftOut | null;
}

/** What making a new key did: made, or the machines changed meanwhile and
    nothing was kept. */
export type AccountNewKeyMade =
  | { result: "made"; overview: AccountOverview }
  | { result: "changed"; machines: AccountPlanMachine[] };

/** The Chord account on this machine, as the core tells it. */
export interface AccountOverview {
  /** Strictly increasing over the core's overviews, so the newest one
      wins whichever way it reached the window. */
  seq: number;
  /** False until the core first read the keychain: whether anyone is
      signed in is not known yet. */
  loaded: boolean;
  /** This machine has no keychain the core can keep a sign-in in. */
  noKeychain: boolean;
  /** The keychain could not be read the last time the core asked it, so
      whether the machine is signed in is not known. */
  unreadable: boolean;
  signedIn: boolean;
  signingIn: boolean;
  login: string | null;
  /** The GitHub display name, where the profile has one. */
  name: string | null;
  picture: string | null;
  /** The name this machine takes in the account, as Keep both names a
      copy after it. */
  machineName: string;
  keys: AccountKeys;
  /** Why settling this machine's keys last failed; the core tries again. */
  keysError: AccountReason | null;
  signInRanOut: boolean;
  sync: AccountSync;
  /** When the account's changes were last read since the app started. */
  lastSynced: number | null;
  /** Kinds the account holds in a form only a newer Chord writes. */
  newerKinds: string[];
  styleTooLarge: boolean;
  /** An epoch of keys the account has and this machine has not taken up. */
  newKeysWanted: number | null;
  /** This machine made the account key it holds, and the user has not
      kept it yet. */
  keyUnshown: boolean;
  /** The pairing this machine started to join with. */
  joining: AccountJoining | null;
  /** While too many pairings started here did not join, when one may be
      started again, in seconds since the Unix epoch. */
  pairingBlockedUntil: number | null;
  /** Machines asking to join, waiting for an answer here. */
  requests: AccountRequest[];
  /** The answers given here to machines asking to join, until dismissed. */
  answers: AccountAnswer[];
  /** The phone this machine adds, with its code or its request. */
  phone?: AccountPhone | null;
  waiting: AccountWaiting[];
  met: AccountMet[];
  kept: AccountKeptCopy[];
  offeredPlugins: AccountOfferedPlugin[];
  projects: AccountSyncedProject[];
  /** The sessions of the user's other machines in projects that sync. */
  elsewhere: ElsewhereSession[];
  /** This machine's sessions that went on on another machine. */
  movedAway?: MovedAway[];
  /** The account's Sessions storage usage, once read. */
  storage?: AccountStorage | null;
  switches: { look: boolean; agentsAndPreferences: boolean; sessions: boolean };
  /** The account was signed out everywhere, and from where, while this
      machine has not signed in since. */
  signedOutEverywhere: "thisMachine" | "anotherMachine" | null;
  /** The address of the account's own pages, ending in a slash: its
      terms and privacy page are under it. */
  pages: string;
}

/** How far the core has gone acting on a session that went on on another
    machine: a turn of it still runs here, its checkout is being kept, the
    newer work is being laid in, or it is done. */
export type MoveStage = "turn" | "keeping" | "laying" | "done";

/** A session of this machine that went on on another machine. */
export interface MovedAway {
  token: string;
  machineId: string;
  /** The machine's name, when the machines were listed. */
  machine: string | null;
  /** When it went on there, in milliseconds. */
  at: number;
  stage: MoveStage;
  /** The branch this checkout's own work was kept on. */
  kept: string | null;
  /** The newer work was laid into this checkout. */
  laid: boolean;
  /** What was laid is work the new home published after the move; else it
      is what that machine took from here. */
  laidThere: boolean;
  /** Taking the newer work is offered, and why in plain words. */
  offer: boolean;
  why: string | null;
}

/** The overview of a machine in no account. */
export const SIGNED_OUT: AccountOverview = {
  seq: 0,
  loaded: true,
  noKeychain: false,
  unreadable: false,
  signedIn: false,
  signingIn: false,
  login: null,
  name: null,
  picture: null,
  machineName: "this machine",
  keys: "unknown",
  keysError: null,
  signInRanOut: false,
  sync: { state: "off" },
  lastSynced: null,
  newerKinds: [],
  styleTooLarge: false,
  newKeysWanted: null,
  keyUnshown: false,
  joining: null,
  pairingBlockedUntil: null,
  requests: [],
  answers: [],
  phone: null,
  waiting: [],
  met: [],
  kept: [],
  offeredPlugins: [],
  projects: [],
  elsewhere: [],
  storage: null,
  switches: { look: true, agentsAndPreferences: true, sessions: true },
  signedOutEverywhere: null,
  pages: ACCOUNT_PAGES,
};

/** One of the account's machines, or a phone. Times are seconds since the Unix epoch;
    a label that does not open is null. */
export interface AccountMachine {
  id: string;
  label: string | null;
  platform: "macos" | "linux" | "windows" | "android" | "ios" | "unknown";
  version: string;
  registered: number;
  lastSeen: number;
  current: boolean;
  /** The machine that added it, for a phone. */
  addedBy?: string | null;
}

/** What removing a machine came to. */
export interface AccountMachineRemoved {
  machines: AccountMachine[];
  /** Whether the removal is signed, so that the other machines can check it
      themselves; one that is not reaches them through the account alone. */
  signed: boolean;
}

/** How a sign-out went. `keyNotKept` refused it with nothing changed: the
    account key may exist only on this machine. */
export type AccountSignOut =
  | { outcome: "signedOut"; removed: boolean; revoked: boolean }
  | { outcome: "keyNotKept" };

/** How signing every machine out went. `signedOut`: every machine is,
    with `cleared` saying this machine's sign-in left its keychain.
    `removed`: another machine had removed this one, so nobody else was
    signed out and this machine must sign in again first. `unknown`: no
    answer came and the account could not be read to tell. */
export type AccountEverywhere =
  | { outcome: "signedOut"; cleared: boolean }
  | { outcome: "removed" }
  | { outcome: "unknown" };

/** How deleting the account went. `otherLogin`: the sign-in was by
    another GitHub account than the one typed, or for another Chord
    account, with the login that signed in when known. `unknown`: no
    answer came and the account could not be read to tell. Only `deleted`
    deleted anything, with `cleared` saying the account's key and records
    left this machine's keychain. */
export type AccountDeleted =
  | { outcome: "deleted"; cleared: boolean }
  | { outcome: "cancelled" }
  | { outcome: "otherLogin"; login: string | null }
  | { outcome: "unknown" };

/** What an export of the account is doing. */
export type AccountExportStage = "account" | "settings" | "history" | "transcripts" | "writing";

/** How far an export is: its stage, and how many of its items are done. */
export interface AccountExportProgress {
  stage: AccountExportStage;
  done: number;
}

/** Where an export was written. */
export interface AccountExported {
  path: string;
  name: string;
  bytes: number;
}

/** How an approval went: `applied` is false when the change no longer
    waited, so nothing was laid here. */
export interface AccountApproved {
  applied: boolean;
  overview: AccountOverview;
}

/** What the user keeps of one clash when joining. */
export interface AccountKept {
  kind: string;
  id: string;
  keep: "both" | "account" | "thisMachine";
  /** The account's copy as the dialog showed it, which keeping both or
      the account's approves. */
  account?: Record<string, unknown>;
}

/** The user's own stylesheet: its text, or none and why the one on disk
    is not handed over. */
export interface UserStyles {
  css: string;
  problem: string | null;
}

/** The settings, and whether a file held them: none held means the window
    has not yet handed over what it kept before there was a file. A file
    that is there and does not parse, empty or cut short, is `unreadable`,
    and its settings are the defaults and say nothing about the file. */
export interface StoredSettings {
  stored: boolean;
  unreadable?: boolean;
  settings: Settings;
}

/** A session's token entry in the core's session store, keyed by conversation id. */
export interface SessionStoreToken {
  token: string;
  project: string;
  team?: string;
}

/** The session store contents kept by a core (`sessions.json`). */
export interface SessionStoreData {
  version?: number;
  revision?: number;
  mine: Record<string, string[]>;
  names: Record<string, string>;
  ownNames: string[];
  placeholderNames: string[];
  tokens: Record<string, SessionStoreToken>;
  versions?: Record<string, number>;
  tokenVersions?: Record<string, number>;
  quarantined?: string[];
  tombstones?: Record<string, Record<string, number>>;
  /** Each conversation's goal, by conversation id. The core alone writes
      them, through the goal requests. */
  goals?: Record<string, SessionGoal>;
  /** The checks of each conversation's goals, by conversation. Absent from
      a core that keeps none. */
  goalChecks?: Record<string, SessionGoalCheck[]>;
  /** Where each conversation forked in Chord was forked from, by its id.
      The core alone writes them, as a fork starts. */
  forks?: Record<string, SessionFork>;
}

/** Where a conversation was forked from: the conversation it goes on
    from, when, in milliseconds since the epoch, and the message of the
    user's it was forked before, absent for the end. Until something is
    said in the fork, the point it goes on from in the harness's own
    terms too, where the harness names one, so it is made again from
    there after a restart. */
export interface SessionFork {
  from: string;
  at: number;
  message?: string;
  entry?: string;
}

/** Who runs a session's goal: the harness's own goals, or Chord, which
    judges after each turn whether the goal is met. */
export type GoalEngine = "native" | "chord";

/** Where a goal's work stands. Whether the user paused it is apart, in
    `paused`. `stopped` is after five tries in a row; `budgetSpent` is the
    harness's own budget spent; `waitsForLimit` is held by a usage limit. */
export type GoalStatus = "active" | "met" | "stuck" | "stopped" | "budgetSpent" | "waitsForLimit";

/** A session's goal as the core keeps it. A status, origin or engine a
    later version of Chord wrote comes as it was written. */
export interface SessionGoal {
  objective: string;
  /** Which setting of the goal this is, fresh each time it is set. */
  generation: string;
  status: GoalStatus;
  /** Set by the user through Chord, or in the harness's own terminal. */
  origin: "user" | "harness";
  /** Who runs it for this session, which can be Chord's judge where the
      harness's own goals are off for it. */
  engine: GoalEngine;
  /** The tokens it may spend, where the harness keeps a budget. */
  budget?: number;
  /** The tokens spent and the seconds worked on it since it was set. */
  tokensUsed: number;
  secondsUsed: number;
  /** The last check that found it not met, with why and when (seconds
      since the epoch). */
  lastCheck?: { reason: string; at: number };
  /** The tries in a row since the user last wrote, each a time it was
      found not met and work went on. It stops after five. */
  tries: number;
  /** What ran Chord's judge for its latest check, where it ran one: the
      model, as its harness names it, and the harness. */
  judge?: { model: string; harness: string };
  /** Paused by the user: the running turn finishes and no more goal turns
      start until Resume. */
  paused: boolean;
  setAt: number;
  updatedAt: number;
}

/** A check of a goal as the core keeps it: the setting it checked and
    which check of it it was; when, in seconds and, where known,
    milliseconds since the epoch; whether it found the goal met, or why
    not; who ran the goal then; its tries in a row once work went on after
    it; the text the turn it judged ended with, or the agent's message
    holding it; and the line Chord sent after it, by its id, with the line
    itself kept for the latest checks. */
export interface SessionGoalCheck {
  generation: string;
  n?: number;
  at: number;
  ms?: number;
  met: boolean;
  reason?: string;
  engine: GoalEngine;
  tries: number;
  after?: string;
  line?: string;
  sent?: string;
}

/** The conversation a goal request is about: the project it runs in, which
    names the core that keeps its goal, its harness, and the integrated
    session running it where one is. */
/** What a session said of its goal, in its harness's own words. `holds`
    comes as a session starts: the last its harness's record says of the
    goal, and when, in seconds since the epoch. */
export type GoalSaid =
  | { kind: "set"; objective: string }
  | { kind: "refused"; objective: string; reason: string }
  | { kind: "cleared"; objective: string | null }
  | { kind: "shown"; text: string }
  | { kind: "notMet"; objective: string; reason: string }
  | {
      kind: "met";
      objective: string;
      reason: string;
      iterations: number | null;
      tokens: number | null;
      seconds: number | null;
    }
  | {
      kind: "failed";
      objective: string;
      reason: string;
      iterations: number | null;
      tokens: number | null;
      seconds: number | null;
    }
  | { kind: "holds"; held: GoalHeld | null; readable: boolean; takes: boolean };

/** A harness's last setting of a goal as its record keeps it: when it was
    set, in milliseconds since the epoch, the checks that found it not met
    since and the last one's reason, and what ended it and when. */
export interface GoalHeld {
  objective: string;
  at: number | null;
  checks: number;
  check: string | null;
  ended: GoalSaid | null;
  endedAt: number | null;
}

export interface GoalTarget {
  project: string;
  conversation: string;
  harness: string;
  session?: string | null;
}

/** A conversation's goal was set or changed. */
export interface GoalChanged {
  host?: string | null;
  conversation: string;
  goal: SessionGoal;
}

/** A conversation's goal was cleared. */
export interface GoalCleared {
  host?: string | null;
  conversation: string;
}

/** The core's current state for one conversation id, returned on conflict. */
export interface SessionStoreConversationEntry {
  id: string;
  version: number;
  tokenVersion?: number;
  projects: string[];
  tombstonedIn: string[];
  name?: string;
  own: boolean;
  placeholder: boolean;
  token?: SessionStoreToken;
  quarantined?: boolean;
}

/** Answer to `sessionStoreUpdate`. */
export interface SessionStoreUpdateOutcome {
  conflict?: boolean;
  revision: number;
  data?: SessionStoreData;
  entry?: SessionStoreConversationEntry;
  entries?: SessionStoreConversationEntry[];
}

/** Answer to `sessionStoreGet` and `sessionStoreHandOver`. */
export interface StoredSessionStore {
  stored: boolean;
  unreadable?: boolean;
  data: SessionStoreData;
}

/** Event emitted whenever a core updates its session store. */
export interface SessionStoreChanged {
  host?: string | null;
  data: SessionStoreData;
}

/** One atomic change applied to a core's session store. */
export type SessionStoreChange =
  | { op: "adopt"; project: string; id: string }
  | { op: "disown"; project: string; id: string }
  | { op: "setName"; id: string; name: string; own?: boolean; placeholder?: boolean }
  | {
      op: "setToken";
      id: string;
      token: string;
      project: string;
      team?: string;
      /** A startup replay, applied only at the token version it was based on. */
      guarded?: boolean;
    }
  | { op: "quarantine"; id: string }
  | { op: "rebind"; id: string; token: string; project: string; team?: string }
  | { op: "removeTokens"; ids: string[] };

/** Words the system said while it checked a password Chord asked for. */
export interface AccountKeySaid {
  words: string;
  error: boolean;
}

export interface Core {
  /** The harnesses the core drives, described: this machine's core's, or
      with `path` the core's on the machine that path is on. */
  harnesses(path?: string): Promise<HarnessDescriptor[]>;
  detect(agent: string): Promise<DetectReport>;
  /** Looks for the agents and git on the login shell's PATH. Nothing is
      sent anywhere and no agent is asked anything. Fresh reads the login
      shell again first, so a program installed since launch is found. */
  setupChecks(fresh?: boolean): Promise<Setup>;
  /** The harness files in `~/.chord/harnesses` on this machine. */
  manifestHarnesses(): Promise<ManifestHarness[]>;
  /** Turns the harness in `file` on or off from the next start. Turning it
      on approves the file with the `hash` it was listed with, and fails
      when the file no longer has it. */
  manifestHarnessSet(file: string, on: boolean, hash: string | null): Promise<void>;
  /** Removes the harness file `file` from this machine and drops its
      switch, where the file still has the `hash` it was listed with. A
      harness the running core offers from it stays until the next start. */
  manifestHarnessRemove(file: string, hash: string): Promise<void>;
  /** The harnesses folder's path, made first where it is missing. */
  manifestFolder(): Promise<string>;
  /** Checks a manifest an agent asked to save, as its keys: a new file,
      or a change to the file `replaces` names. Fails with the reason it
      will not do. */
  manifestCheck(
    fields: Record<string, unknown>,
    replaces: string | null,
    today: string,
  ): Promise<ManifestChecked>;
  /** Writes a checked manifest, off: a new file, or a change over the file
      whose hash is `previous`. */
  manifestWrite(file: string, text: string, hash: string, previous: string | null): Promise<void>;
  /** Takes back a manifest written as `hash`: removes it, or puts back
      `previous`, the text it had. */
  manifestUndo(file: string, hash: string, previous: string | null): Promise<void>;
  /** The welcome is gone through: the main window takes its place, with a
      cross-fade when motion is true. With `answered`, the account's ask in
      it is noted as answered and is not asked again. */
  welcomeContinue(motion?: boolean, answered?: boolean): Promise<void>;
  /** Opens the welcome over the main window. */
  welcomeShow(): Promise<void>;
  /** Opens About. */
  aboutOpen(): Promise<void>;
  /** The app's version, the system and the processor, for About. */
  aboutInfo(): Promise<AboutInfo>;
  /** Opens the native folder picker. Null when the user cancels. */
  pickProject(): Promise<string | null>;
  /** Opens the native picker for files of any kind, several at once.
      Empty when the user cancels. */
  pickFiles(): Promise<string[]>;
  /** Opens the native save dialog in the Downloads folder with `name`
      filled in. The path chosen, or null when the user cancels. */
  pickSavePath(name: string): Promise<string | null>;
  /** Copies a file of this machine to `to`, replacing what is there. */
  copyFile(from: string, to: string): Promise<void>;
  projectInfo(path: string): Promise<ProjectInfo>;
  setWindowTitle(title: string): Promise<void>;
  /** Opens a link in the system browser. */
  openUrl(url: string): Promise<void>;
  /** The window's own controls, for the platforms where the app draws them. */
  windowControl(action: "minimize" | "maximize" | "close"): Promise<void>;
  /** The native popup that stands in for a menu bar on those platforms. */
  openAppMenu(): Promise<void>;
  /** Where the middle of the sessions pane's header is, in CSS pixels
      from the window's top, for the platform's own controls to sit on. */
  controlsCentre(centre: number): Promise<void>;
  /** Opens the system's emoji palette, which puts what is chosen where the
      keyboard is. Only macOS has one an app can open. */
  emojiPalette(): Promise<void>;
  /** Where the cursor is, in CSS pixels from the window's top left, as the
      window itself knows it, outside the page too; null when it cannot
      say. */
  cursorInWindow(): Promise<{ x: number; y: number } | null>;
  /** The window started into full screen, with true, or back out, with
      false. Only macOS says; its controls are away while it is in. */
  onFullScreen(handler: (fullScreen: boolean) => void): Promise<() => void>;
  /** A count on the app's icon, or none. Sessions waiting for the user. */
  setBadge(count: number | null): Promise<void>;
  /** A notification from the system, under a name of the window's own.
      Where the system allows, one sent again under the same name takes
      the place of the last, a click on one brings the window forward and
      is told through `onNoticeClicked`, and `unnotify` takes one away;
      elsewhere it is shown and left as the system leaves it. */
  notify(title: string, body: string, id: string): Promise<void>;
  /** Takes the notification of that name away from the system's list. */
  unnotify(id: string): Promise<void>;
  /** A notification was clicked, by its name, with the window brought
      forward. */
  onNoticeClicked(handler: (id: string) => void): Promise<() => void>;
  /** The window became the one in front, with true, or stopped being it,
      with false, as the system says. */
  onWindowFocus(handler: (focused: boolean) => void): Promise<() => void>;
  /** A short, quiet chime. */
  chime(): Promise<void>;
  spawn(
    options: SpawnOptions,
    onOutput: (bytes: Uint8Array) => void,
  ): Promise<Spawned>;
  /** Starts an agent as an integrated session. Its news arrives through
      `onIntegratedEvent`, `ready` first, possibly before this resolves.
      Fails with an error `isUntrusted` knows in a folder the agent does
      not trust. */
  integratedStart(options: IntegratedStartOptions): Promise<IntegratedStarted>;
  /** Records that the user trusts the folder a session would run in. */
  integratedTrust(options: IntegratedTrustOptions): Promise<void>;
  /** Runs the agent's own sign-in for an account on this machine, which
      opens the browser, and resolves once it has ended and the agent has
      said whether the account is signed in. */
  signIn(options: SignInOptions): Promise<SignInOutcome>;
  /** Cancels the sign-in running under the id; false when none is. */
  signInCancel(id: string): Promise<boolean>;
  /** Sends the user's message under `message`, a UUID the caller chose and
      has not used in the session; events name the message by it. With
      questions in `answering`, the message is the user's reply to those
      the agent still waits on, in place of an answer, where the agent
      takes one so; otherwise they stay open. */
  integratedSend(
    id: string,
    message: string,
    text: string,
    images?: IntegratedImage[],
    answering?: string[],
  ): Promise<void>;
  /** Stops the running turn. Queued messages stay queued. The turn's end
      arrives as an event afterwards. */
  integratedInterrupt(id: string): Promise<void>;
  /** Sends the messages that wait for a turn now, in the order sent, and
      says how: `stopped` when the running turn was stopped for them, after
      which the agent takes them all at once; `delivering` when the running
      turn takes them in; `nothingWaiting` when the agent had none waiting
      by then. Fails saying why when they cannot go now. */
  integratedSendNow(id: string): Promise<IntegratedSentNow>;
  /** Takes back a message the agent has not taken yet; it comes back as
      withdrawn. Fails once the agent has taken it. A command that waits is
      taken back the same way, by its id. */
  integratedWithdraw(id: string, message: string): Promise<void>;
  /** Runs `text`, a line the user typed after a `!`, in the session's
      folder, under `command`, an id the window chose that no message or
      command of the session has. `offered` says the agent offered it to
      the user, and the agent then goes on from its result in a turn.
      Resolves once the core took it; where it stands comes as `command`
      events, its output as `commandOutput`. */
  integratedRun(id: string, command: string, text: string, offered: boolean): Promise<void>;
  /** Stops a running command; it ends as stopped. */
  integratedStopCommand(id: string, command: string): Promise<void>;
  /** Compacts the conversation, in the agent's own way, with what the
      summary should keep where the agent takes that. Resolves once asked;
      `compacting` and `compacted` follow. */
  integratedCompact(id: string, instructions?: string): Promise<void>;
  /** Asks the agent to review code. Resolves once sent, and rejects with
      the core's words when it is refused, as while a turn runs; the review
      then comes as a turn of its own, with `reviewStarted` and, once done,
      `reviewed`. */
  integratedReview(id: string, target: ReviewTarget): Promise<void>;
  /** Starts signing in again to the MCP server named, for an agent that
      signs in to its servers itself: resolves with the page the user signs
      in on, for the window to open; `mcpSignIn` tells how it ends. */
  integratedSignIn(id: string, server: string): Promise<string>;
  /** Answers a permission request with a choice it offered; `message`
      goes with a choice that takes one. */
  integratedAnswer(
    id: string,
    request: string,
    choice: PermissionChoice,
    message?: string,
  ): Promise<void>;
  /** Answers a question: per question, the labels picked or, where the
      question takes them, the user's own words. Null declines to answer. */
  integratedReply(
    id: string,
    request: string,
    answers: string[][] | null,
  ): Promise<void>;
  /** Switches the model, mode or effort, and turns reading only on or
      off, each that is given. Resolves to what the session now runs on. */
  integratedConfigure(
    id: string,
    settings: { model?: string; mode?: string; effort?: string; readsOnly?: boolean; agent?: AgentValues },
  ): Promise<IntegratedRunsOn>;
  /** What a window that comes to the session late reads to catch up.
      Resolves once every event that went out before it has arrived. */
  integratedSnapshot(id: string): Promise<IntegratedSnapshot>;
  /** What a conversation said and did before; null for an agent whose
      history the core does not read. Rejects where the agent could not
      read it, as for a thread Codex does not know. */
  integratedHistory(options: IntegratedHistoryOptions): Promise<IntegratedHistory | null>;
  /** The images of a history read with its images apart, by their refs,
      in the order asked, each with its data; null for one the history no
      longer holds. The history is read once for them all. */
  historyImages(of: HistoryOf, refs: string[]): Promise<(IntegratedImage | null)[]>;
  /** The agents installed for each harness, harness by harness, read on
      the project's machine under the harness's directory for the account,
      or its own, harness by harness in the order they are offered. */
  installedAgents(project: string, account: AccountDirs): Promise<InstalledAgent[]>;
  /** Models and profiles read on the project's machine for the harness. */
  harnessModels(agent: HarnessId, project: string, configDir?: string): Promise<HarnessModels>;
  harnessProfiles(agent: HarnessId, project: string, configDir?: string): Promise<NamedProfile[]>;
  /** The accounts of those given, by name, that a session of the harness
      can start under on the project's machine: each whose directory for
      the harness is there, and each that names none for it. */
  accountsHere(agent: HarnessId, project: string, accounts: Record<string, AccountDirs>): Promise<string[]>;
  /** The usage limits of an account, as its machine holds them or has just
      read them; null where there are none. */
  accountLimits(
    options: AccountLimitsOptions,
  ): Promise<Extract<IntegratedEventBody, { type: "limits" }> | LimitsTold | null>;
  /** Reads an account's limits now, as the user asks: once a minute at
      most, never beside a read under way, and never where a read would
      start a sign-in, which `refused` says. Null where the agent's limits
      are not read; rejects where the machine's core is older. */
  refreshLimits(options: RefreshLimitsOptions): Promise<LimitsTold | null>;
  /** Where the session's conversation can go back to, for a session at
      rest: for each message of the user's, whether the conversation and
      the files can go back to before it. Codex's are read through a Codex
      of the core's own, which takes a second or two. */
  integratedRewindPoints(id: string): Promise<IntegratedPoints>;
  /** What putting the files back as they were before a message would
      change, as the agent's own dry run says, with nothing changed.
      Rejects in the agent's words where it cannot put them back to there,
      and for Codex, which puts no files back. */
  integratedRewindPreview(id: string, message: string): Promise<IntegratedPreview>;
  /** Takes a session at rest back to before a message of the user's: with
      `conversation`, the message and everything after it leave the
      conversation; with `files`, the files a preview showed the user, the
      files go back first, as they were before it. Claude Code is stopped
      and started again under a new id, keeping the row's token and the
      settings it runs on, and the session it went back from ends before
      this resolves; Codex goes on in the same session. `rewound` has gone
      out on the session that goes on before this resolves, where the
      conversation or the files went back. Until this resolves the session refuses
      messages and compaction, saying "the session is going back", whoever
      sends them, and once a Claude Code session has ended for its restart,
      "no such session": a window holds what it sends meanwhile, either way,
      for the session the answer names. Rejects, with nothing changed, where it cannot go back
      there, and where the agent would now put back a file the preview did
      not show, saying the files changed since they were shown. */
  integratedRewind(
    id: string,
    message: string,
    what: { conversation: boolean; files: string[] | null },
  ): Promise<IntegratedWentBack>;
  /** Undoes the going back of Claude Code's conversation that started
      this session, while nothing has gone on in it since and it put no
      files back: the session is started again under a new id on the
      conversation as it was, and the one undone ends before this
      resolves. Rejects, with nothing changed, where it cannot. */
  integratedRewindUndo(id: string): Promise<IntegratedWentBack>;
  /** Whether a conversation is held at the point it went back to, which
      its agent writes down only with the next message sent from there.
      Until then a terminal that resumes it goes on with what was gone back
      on, since Claude Code's terminal does not take the point, and a line
      typed there makes that the conversation for good: a window says so
      before it opens one, and offers to send a message first. Needs no
      session running. */
  integratedHeld(options: IntegratedHistoryOptions): Promise<boolean>;
  /** Ends the session. Resolves at once; `ended` follows. */
  integratedStop(id: string): Promise<void>;
  /** Every integrated session's news, each event naming its session. */
  onIntegratedEvent(
    handler: (event: IntegratedEvent) => void,
  ): Promise<() => void>;
  /** Resolves to the pty id. Ended like a session, through `onSessionEnded`. */
  spawnShell(
    options: ShellOptions,
    onOutput: (bytes: Uint8Array) => void,
  ): Promise<string>;
  /** Shows a terminal on another machine that this run of the app never
      had, one kept from before the app ended or the window loaded: its
      bytes go to `onOutput` from the start of what the machine keeps.
      Answers how it ended where it ended while nothing here heard it, and
      null while it runs. Fails where the machine runs no such terminal. */
  ptyReattach(id: string, onOutput: (bytes: Uint8Array) => void): Promise<PtyEnd | null>;
  write(id: string, data: string): Promise<void>;
  /** Tells a pty the size its terminal is drawn at. `active` says it was
      typed in or clicked here, which on a machine other computers reach
      makes this the window the pty is sized for; a size only measured is
      kept and used where no other window set one. Answers the size the
      pty runs at on such a machine, and null elsewhere. */
  resize(id: string, cols: number, rows: number, active?: boolean): Promise<PtySize | null>;
  /** A terminal on a machine was sized for one window: by its pty id. */
  onPtySized(handler: (sized: PtySized) => void): Promise<() => void>;
  kill(id: string): Promise<void>;
  /** Where the process is working now. Null when the OS will not say. */
  ptyCwd(id: string): Promise<string | null>;
  /** What runs under a pty's process, the process itself left out. */
  ptyProcesses(id: string): Promise<Process[]>;
  stopProcess(id: string, pid: number): Promise<void>;
  /** The plugin sources on this machine, with their plugins and states. */
  pluginSources(): Promise<PluginSource[]>;
  pluginAdd(location: string, reference: string | null): Promise<PluginSource>;
  /** Clones a source the app's own list names, so its plugins can run. */
  pluginFetch(id: string): Promise<PluginSource>;
  pluginRemove(id: string): Promise<void>;
  /** A newer commit on the source's ref, or null when there is none. */
  pluginCheck(id: string): Promise<string | null>;
  pluginUpdate(id: string): Promise<PluginSource>;
  pluginEnable(id: string, name: string, on: boolean): Promise<PluginSource>;
  /** The projects open, each machine told the ones on it, so the plugins
      running there know which projects they serve. */
  pluginProjects(paths: string[]): Promise<void>;
  onPluginState(
    handler: (event: PluginStateEvent) => void,
  ): Promise<() => void>;
  /** A plugin's section has rows for a project, or none left. */
  onPluginSection(
    handler: (event: PluginSectionEvent) => void,
  ): Promise<() => void>;
  /** An action went wrong, for the plugin's sections to say. */
  onPluginNotice(
    handler: (event: PluginNoticeEvent) => void,
  ): Promise<() => void>;
  /** A plugin's notification that names no session. */
  onPluginNotify(
    handler: (event: PluginNotifyEvent) => void,
  ): Promise<() => void>;
  /** A plugin's mark on a session's row, new, changed or gone. */
  onPluginMark(handler: (event: PluginMarkEvent) => void): Promise<() => void>;
  /** A plugin asks for a web address to open in the user's browser. */
  onPluginOpenUrl(
    handler: (event: PluginOpenUrlEvent) => void,
  ): Promise<() => void>;
  /** An enabled plugin came to listen for commands, or the last one
      stopped, so the hooks' shell hook is to go in or come out. */
  onPluginHears(
    handler: (event: PluginHearsEvent) => void,
  ): Promise<() => void>;
  /** Takes an action on a section's header or row. Rejects with the reason
      when the plugin is not running. */
  pluginAction(request: PluginActionRequest): Promise<void>;
  /** A plugin's commands for the palette in a project, new, changed or
      gone. */
  onPluginPalette(
    handler: (event: PluginPaletteEvent) => void,
  ): Promise<() => void>;
  /** Tells a plugin one of its palette commands was picked. Rejects with
      the reason when the plugin is not running or has no such command;
      what goes wrong later arrives as the plugin's notice. */
  pluginPalettePick(request: PluginPalettePickRequest): Promise<void>;
  /** A plugin's page for a project, new or gone. */
  onPluginView(handler: (event: PluginViewEvent) => void): Promise<() => void>;
  /** A message from a plugin for its open page. */
  onPluginViewData(
    handler: (event: PluginViewDataEvent) => void,
  ): Promise<() => void>;
  /** Carries a message from a plugin's page to the plugin. */
  pluginViewMessage(request: PluginViewMessageRequest): Promise<void>;
  /** A plugin asks to start a session, for the user to allow or not. */
  onPluginStart(handler: (event: PluginStartEvent) => void): Promise<() => void>;
  /** A plugin sends a line to a session it started. */
  onPluginSend(handler: (event: PluginSendEvent) => void): Promise<() => void>;
  /** Tells the plugin what came of its line. */
  pluginSent(project: string, request: string, outcome: PluginSentOutcome): Promise<void>;
  /** A plugin tells a session it heard from a line. */
  onPluginTell(handler: (event: PluginTellEvent) => void): Promise<() => void>;
  /** Tells the plugin what came of its tell. */
  pluginTold(project: string, request: string, outcome: PluginToldOutcome): Promise<void>;
  /** A plugin that tells sessions heard from one. */
  onPluginHeard(handler: (event: PluginHeardEvent) => void): Promise<() => void>;
  /** Says what sessions of a project are called now, which session started
      each and which it goes on from, for the plugins to be told again where
      any of them changed. Answers the ids that were taken: a running
      session the core there does not know yet is not among them. */
  pluginSessionsTold(project: string, sessions: SessionNews[]): Promise<string[]>;
  /** Tells the core whether a plugin's start began a session, so it keeps
      the request only for one that did. The plugin hears nothing of it. */
  pluginStartSettled(project: string, request: string, started: boolean): Promise<void>;
  onSessionEnded(handler: (ended: SessionEnded) => void): Promise<() => void>;
  /** An agent that mints its own ids has written one down for a session. */
  onSessionIdentified(
    handler: (identified: SessionIdentified) => void,
  ): Promise<() => void>;
  /** A session hook fired, for projects with the hooks installed. */
  onSessionEvent(handler: (event: SessionEvent) => void): Promise<() => void>;
  /** The agent asked to show the user a place in a file. */
  onShowRequest(handler: (request: ShowRequest) => void): Promise<() => void>;
  /** The agent asked to present media. */
  onPresentRequest(
    handler: (request: PresentRequest) => void,
  ): Promise<() => void>;
  /** How much a session keeps in its notes, read where its project is,
      and with `page`, their readable copy written for the viewer. */
  notesKept(project: string, token: string, page: boolean): Promise<NotesKept>;
  /** The brief and list of notes a fresh start of a session is given, or
      null when it keeps none. */
  notesBriefing(project: string, token: string): Promise<string | null>;
  /** Lets go of the notes of these sessions of a project. */
  notesForget(project: string, tokens: string[]): Promise<void>;
  /** Ends the team's run the session with this token leads, where its
      project is: its gates hold nothing from then on. True when it led
      one; a session that leads none ends nothing. */
  runEnd(project: string, token: string): Promise<boolean>;
  /** The teams a lead of a project may be started with, as a start finds
      them where the project is: the settings file's own, or for a file
      with none, those its workflows give. */
  teamsInUse(project: string): Promise<Team[]>;
  /** Every problem with a team being edited, the one that matters most
      first, beside the other teams in use where the project is.
      `editing` is the name the team was opened with, null for a new one;
      a path that matches no file in `folders` gets a quiet hint. */
  teamCheck(
    project: string,
    draft: Team,
    editing: string | null,
    folders: string[],
  ): Promise<TeamProblem[]>;
  /** The team's run the session with this token is in, as its lead or a
      member, read where its project is; null when it is in none. */
  runState(project: string, token: string): Promise<RunState | null>;
  /** The user's waiver of a gate of the run the session with this token
      is in, with why, for the plan or the change as it stands now. A
      reason is required; a gate already waived takes the new one. `seen`
      is what the window showed of the run; the waiver is refused when the
      plan or a change the gate judges moved on from it. */
  runWaive(project: string, token: string, gate: number, reason: string, seen: RunSeen): Promise<RunWaiver>;
  /** Allows another round of a gate of the run the session `token` is
      in, in every place it waits for the user in, for `seen`, what the
      window showed of the run. */
  runAllowRound(project: string, token: string, gate: number, seen: RunSeen): Promise<RunAllowance[]>;
  /** Something was written to a team's run that can change how its gates
      stand, named by its lead's token: read it again with `runState`. A
      change to the files is not told; it shows on the next read. */
  onRunChanged(handler: (changed: { lead: string }) => void): Promise<() => void>;
  /** Adds an entry to a session's usage log, where its project is. With
      `transcript`, for a turn of a session in a terminal, the core reads
      the turn's tokens and the context from the conversation's transcript
      where the harness's records hold them. */
  usageLog(
    project: string,
    token: string,
    entry: Record<string, unknown>,
    transcript?: { agent: HarnessId; cwd?: string; session: string; configDir?: string },
  ): Promise<void>;
  /** How a session's conversation is taken up again, judged where its
      project is: whole, or fresh from the briefing the answer holds. */
  goingOn(options: GoingOnOptions): Promise<GoingOn>;
  /** Reads an image or a PDF for the window, wherever the path is. */
  readMedia(path: string): Promise<Media>;
  /** Keeps a copy of each file, where the files are, and gives each copy's
      path in the order asked, or null where none was made. A page's copy
      has with it the files of its folder that its markup names. */
  keepMedia(files: string[], project: string): Promise<(string | null)[]>;
  /** Removes copies `keepMedia` made; any other path is left alone. */
  forgetMedia(files: string[]): Promise<void>;
  /** Whether each file is not there. */
  mediaGone(files: string[]): Promise<boolean[]>;
  /** An image a Markdown document names by a path relative to itself,
      read in the document's project where the project is: `root` is the
      project, `document` the document's path in it and `file` the image's
      path from the document. Refused unless it is an image in the project
      and no hidden file. */
  readDocumentImage(root: string, document: string, file: string): Promise<Media>;
  /** An image on the web a Markdown document names, fetched by the core
      once the user loaded it, since the window loads none from the web
      itself. Rejects with why when it could not be fetched or is not an
      image. */
  fetchWebImage(address: string): Promise<Media>;
  /** How big a file is, and whether it is a folder, read where it is. */
  fileInfo(path: string): Promise<FileInfo>;
  /** The address an HTML page's relative references resolve against:
      its own folder's files, served by the app under a token for the
      page, wherever the page is. */
  pageFilesBase(page: string): Promise<string>;
  /** What a file a page names beside it is, or rejects with why the page
      may not load it. `file` is relative to the page's folder, decoded. */
  checkPageFile(page: string, file: string): Promise<{ mime: string; size: number }>;
  /** The address a frame of the window's loads `html` from, served by the
      app with a policy that holds it to no network. A document loaded
      from there takes no policy from the window. */
  pageFrame(html: string, drawing?: string): Promise<string>;
  /** What a page could load anyhow: each file it names above its folder,
      or a script file, with why it still may not be loaded, null when it
      may. `root` is the Chord project it was presented in. Allows
      nothing. */
  pageAnyhow(page: string, root: string | null): Promise<{ folder: string[]; files: AnyhowFile[] }>;
  /** A base address for a drawing of a page that loads anyhow the files
      in `shown`, what the user was shown as loadable, that the core allows
      now, and what it said of each file. */
  pageFilesAnyhow(
    page: string,
    root: string | null,
    shown: string[],
  ): Promise<{ base: string; files: AnyhowFile[] }>;
  /** Lets the document at an address `pageFrame` gave go. */
  forgetPageFrame(address: string): Promise<void>;
  /** Lets the drawing at a base address `pageFilesBase` or
      `pageFilesAnyhow` gave go: it then answers nothing. */
  forgetPageFiles(base: string): Promise<void>;
  onDiffRequest(handler: (request: DiffRequest) => void): Promise<() => void>;
  onTerminalRequest(
    handler: (request: TerminalRequest) => void,
  ): Promise<() => void>;
  onNotifyRequest(
    handler: (request: NotifyRequest) => void,
  ): Promise<() => void>;
  /** A conversation's agent named its own row. */
  onNameRequest(handler: (request: NameRequest) => void): Promise<() => void>;
  /** A session called one of the conductor's tools. */
  onConductRequest(
    handler: (request: ConductRequest) => void,
  ): Promise<() => void>;
  /** The agent gave up on a conductor call: nobody is waiting for its
      answer any more. */
  onConductCancel(
    handler: (request: ConductCancel) => void,
  ): Promise<() => void>;
  /** Tells the other computers on the call's machine that a conductor's
      call this window carries out put a question to the user, or has it
      answered. Nothing for a call on this computer's own core. */
  conductAsking(id: string, cwd: string, asking: boolean): Promise<void>;
  /** Another computer carrying out a conductor's call put a question to
      the user for it, or has it answered. */
  onConductAsking(handler: (news: ConductAsking) => void): Promise<() => void>;
  /** The window's one answer to a conductor call: the text the agent
      reads, or the reason it could not be done. The directory the call
      came from says which machine waits for it. */
  conductAnswer(
    id: string,
    cwd: string,
    content: string | null,
    error: string | null,
  ): Promise<void>;
  /** A session called one of the browser's tools. */
  onBrowserRequest(
    handler: (request: BrowserRequest) => void,
  ): Promise<() => void>;
  /** The window's one answer to a browser call: the text the agent reads,
      or the reason it could not be done. The directory the call came from
      says which machine's tool server waits for it. */
  browserAnswer(
    id: string,
    cwd: string,
    content: string | null,
    error: string | null,
  ): Promise<void>;
  /** A session called one of the settings tools. */
  onSettingsRequest(
    handler: (request: SettingsRequest) => void,
  ): Promise<() => void>;
  /** The window's one answer to a settings call. The directory the call
      came from says which machine's tool server waits for it. */
  settingsAnswer(
    id: string,
    cwd: string,
    content: string | null,
    error: string | null,
  ): Promise<void>;
  /** An agent asked the user for a secret. */
  onSecretRequest(handler: (request: SecretRequest) => void): Promise<() => void>;
  /** An ask for a secret ended without the user's answer: it timed out,
      its name was forgotten, or its session ended. */
  onSecretCancel(handler: (request: { id: string }) => void): Promise<() => void>;
  /** The names a session holds secrets under changed. */
  onSecretsChanged(handler: (change: SecretsChanged) => void): Promise<() => void>;
  /** The user's answer to an ask for a secret: the value, which the core
      holds in memory for the ask's session, or null for "Don't give it".
      The directory the ask came from says which machine holds it. */
  secretGive(id: string, cwd: string, value: string | null): Promise<void>;
  /** Drops a secret a session holds. Forgetting a name not held is no
      error. */
  secretForget(cwd: string, session: string, name: string): Promise<void>;
  /** The names every session on the machine `cwd` routes to holds
      secrets under, by session token. */
  secretNames(cwd: string): Promise<Record<string, string[]>>;
  /** The text with every value the session holds replaced by
      `{{secret:NAME}}`, and the names replaced. */
  secretSwap(cwd: string, session: string, text: string): Promise<{ text: string; names: string[] }>;
  /** Makes a worktree of the project, and answers with its absolute path. */
  worktreeAdd(
    project: string,
    name: string,
    accounts: AccountDirs[],
  ): Promise<string>;
  /** Takes the work of the session whose checkout is at `from` into a new
      worktree of the project at `into`, on a branch named after `name`,
      wherever each of them is. Rejects with why nothing was taken. */
  takeWork(
    from: string,
    into: string,
    name: string,
    uncommitted: TakeUncommitted,
    message: string | null,
  ): Promise<TakenWork>;
  /** The `orchestrator` folder under the workbench's home, which the
      sessions pane lists while it holds past sessions. Nothing makes it. */
  orchestratorDir(): Promise<string>;
  /** The `chats` folder under the workbench's home, where conversations
      that belong to no project run, with the files in it the workbench did
      not write that can change what an agent does there. The core makes
      it when asked, and refuses a link or a file in its place. */
  chatsDir(): Promise<ChatsFolder>;
  /** The worktrees of those names the app made under a project, with what
      is in them. Each takes a status of the whole tree to read. An older
      core on another machine answers with every one of them. */
  worktrees(project: string, names: string[]): Promise<Worktree[]>;
  /** Removes one of those and its branch, and what the hooks put in each
      account's agent state for it. Refused for a tree with uncommitted
      work or a branch with commits the project lacks. */
  worktreeRemove(
    project: string,
    name: string,
    accounts: AccountDirs[],
  ): Promise<void>;
  /** Puts what the user is looking at on record on the project's machine,
      or clears it there with null. */
  setSelection(project: string, selection: Selection | null): Promise<void>;
  /** Files dragged over and dropped on the window. The webview never gets
      the DOM events for these; the window takes them and reports paths. */
  onFileDrag(handler: (drag: FileDrag) => void): Promise<() => void>;
  /** Settings was chosen from the native menu. */
  onOpenSettings(handler: () => void): Promise<() => void>;
  /** The settings of the machine the window runs on. */
  settingsGet(): Promise<StoredSettings>;
  /** Lays a change over the settings: only the fields it names change,
      keys and hooks whole. Rejects with the reason when a value will not
      do, and then nothing changes. Answers with the settings as they now
      are. */
  settingsSet(change: Partial<Settings>): Promise<Settings>;
  /** Hands over the settings the window holds, for a machine whose file is
      not there. They are written only if it is still not there when the
      core comes to write; a file that is there by then stands, and is what
      the answer holds. */
  settingsHandOver(held: Settings): Promise<StoredSettings>;
  /** The settings changed, by this window, another, or an edit to the
      file. */
  onSettingsChanged(handler: (settings: Settings) => void): Promise<() => void>;
  /** The settings file was there and is gone: the window hands over the
      settings it holds. A core that cannot say leaves it out. */
  onSettingsMissing?(handler: () => void): Promise<() => void>;
  /** Reads the session store of the core owning `project` (empty string for
      the local machine, `chord://<machine>/...` for a remote machine). */
  sessionStoreGet(project: string): Promise<StoredSessionStore>;
  /** One-time handover of legacy window storage to the core owning `project`.
      Creates the file when missing or merges per conversation without
      re-adding tombstoned rows or overwriting versioned entries. */
  sessionStoreHandOver(project: string, held: SessionStoreData): Promise<StoredSessionStore>;
  /** Applies one mutation directly to the session store of the core owning
      `project` when `baseVersion` still matches, returning a conflict with
      the conversation's current entry otherwise. */
  sessionStoreUpdate(
    project: string,
    change: SessionStoreChange,
    baseVersion?: number,
  ): Promise<SessionStoreUpdateOutcome>;
  /** The session store changed on a local or remote core. */
  onSessionStoreChanged(handler: (event: SessionStoreChanged) => void): Promise<() => void>;
  /** Sets a conversation's goal in place of any it had, with a budget of
      tokens where its harness keeps one; answers with the goal kept. */
  goalSet(target: GoalTarget, objective: string, budget?: number | null): Promise<SessionGoal>;
  /** Clears a conversation's goal, the setting of it `generation` names;
      answers whether it had one. A goal set again since is refused. */
  goalClear(target: GoalTarget, generation: string): Promise<boolean>;
  /** Pauses a conversation's goal, the setting of it `generation` names:
      no more goal turns after the running one. */
  goalPause(target: GoalTarget, generation: string): Promise<SessionGoal>;
  /** Resumes a conversation's goal, the setting of it `generation` names,
      with its tries counted afresh. */
  goalResume(target: GoalTarget, generation: string): Promise<SessionGoal>;
  /** Gives a conversation's goal, the setting of it `generation` names,
      `budget` tokens in all, null for no limit, where its harness keeps a
      budget. What was spent on it is kept, and a budget at or below it is
      refused; answers with the goal kept. */
  goalBudget(target: GoalTarget, generation: string, budget: number | null): Promise<SessionGoal>;
  /** A conversation's goal was set or changed, on a local or remote core. */
  onGoalChanged(handler: (event: GoalChanged) => void): Promise<() => void>;
  /** A conversation's goal was cleared, on a local or remote core. */
  onGoalCleared(handler: (event: GoalCleared) => void): Promise<() => void>;
  /** The user's own stylesheet on the machine the window runs on. */
  stylesGet(): Promise<UserStyles>;
  /** Writes it, once it passes; rejects with the reason when it does not.
      An empty sheet takes the file away. */
  stylesSet(css: string): Promise<UserStyles>;
  /** The stylesheet changed, by a window or an edit to the file. */
  onStylesChanged(handler: (styles: UserStyles) => void): Promise<() => void>;
  /** The Chord account on the machine the window runs on. */
  accountOverview(): Promise<AccountOverview>;
  /** Signs in, opening the sign-in page in the browser, and settles once
      the browser comes back or the sign-in is cancelled. */
  accountSignIn(): Promise<AccountOverview>;
  accountSignInCancel(): Promise<void>;
  accountSignOut(): Promise<AccountSignOut>;
  /** Signs every machine on the account out, this one too. */
  accountSignOutEverywhere(): Promise<AccountEverywhere>;
  /** Deletes the account once a sign-in through GitHub again, opened in
      the browser, shows the user is `login`. A sign-in made for it in the
      last minutes is used again. */
  accountDelete(login: string): Promise<AccountDeleted>;
  /** Writes what the account holds into a zip in the Downloads folder,
      named for `day` (YYYY-MM-DD); null when it was cancelled. */
  accountExport(day: string): Promise<AccountExported | null>;
  accountExportCancel(): Promise<void>;
  onAccountExportProgress(handler: (progress: AccountExportProgress) => void): Promise<() => void>;
  accountMachines(): Promise<AccountMachine[]>;
  /** Removes another machine, and answers the machines left and whether the
      removal is signed. Refuses this machine. */
  accountMachineRemove(id: string): Promise<AccountMachineRemoved>;
  /** Gives this machine a new name in the account, which every machine of
      the account reads, and answers the machines. Refuses a name that is
      empty, too long or holds a control character. */
  accountMachineRename(name: string): Promise<AccountMachine[]>;
  accountSwitch(part: AccountSyncPart, on: boolean): Promise<AccountOverview>;
  accountProjectSync(identity: ProjectIdentity, name: string, on: boolean): Promise<AccountOverview>;
  accountProjectNever?(identity: ProjectIdentity, never: string[]): Promise<AccountOverview>;
  /** Reads the account's Sessions storage usage, limits, retention and (when
      `includeStreams` is true) the full stream list. */
  accountStorage?(includeStreams?: boolean): Promise<AccountStorage>;
  /** Sets how many days cloud copies are kept, or null for until space runs out. */
  accountStorageRetention?(days: number | null): Promise<AccountStorage>;
  /** Removes cloud copies last uploaded before `olderThan` (seconds since epoch). */
  accountStorageEvict?(olderThan: number): Promise<AccountStorage>;
  /** Tells the core the sessions this window holds; it writes those of
      projects that sync, with their notes and work, to the account. */
  accountSessionsHere(rows: SessionHereRow[]): Promise<void>;
  /** Tells the core the sessions `tokens` were archived or pruned off the
      list; their records leave the account. */
  accountSessionsGone(tokens: string[]): Promise<void>;
  /** Marks the session `token` of `project` read as of its turn at
      `turn` on the machine that holds it. */
  sessionsHeldRead(project: string, token: string, turn: number | null): Promise<void>;
  /** Hears another device mark a session this window holds read. */
  onSessionsHeldRead(handler: (event: SessionsHeldRead) => void): Promise<() => void>;
  /** Hears the sessions a machine holds change, this one or another. */
  onSessionsHeld(handler: (event: SessionsHeldChanges) => void): Promise<() => void>;
  /** The briefing a fresh session goes on from for another machine's
      session, from its notes as they reached the account. */
  accountElsewhereBriefing(token: string): Promise<string>;
  /** The checks of another machine's session, read against the project
      `folders` the window has open, with the work going `into` the
      place asked for and under the harness `account` named, when given. */
  accountContinueChecks(
    token: string,
    folders: string[],
    into: ContinueDestination | null,
    account: string | null,
  ): Promise<ContinueChecks>;
  /** Continues another machine's session here, telling each step on
      `onAccountContinueProgress`. A step that fails or is cancelled
      undoes what it did. `attempt` names this press of Continue, and a
      cancel names it back. */
  accountContinue(choice: ContinueChoice, attempt: string): Promise<ContinueOutcome>;
  /** Cancels the run of continuing `attempt` names before its next step,
      or before it begins when its request has not reached the core. */
  accountContinueCancel(attempt: string): Promise<void>;
  onAccountContinueProgress(handler: (progress: ContinueProgress) => void): Promise<() => void>;
  /** Claims the home again for the session `token`, whose claim could not
      be read; undoes what continuing did when another machine has it. */
  accountContinueClaim(token: string): Promise<ContinueOutcome>;
  /** Undoes what continuing the session `token` did, whose claim could not
      be read; answers what could not be undone and where the checkout is. */
  accountContinueUndo(token: string): Promise<ContinueUndone>;
  /** Lets go of the run of the session `token` whose claim could not be
      read, keeping the conversation and the work as they are. */
  accountContinueForget(token: string): Promise<void>;
  /** Takes the newer work of this machine's session `token`, which went
      on on another machine, into its checkout, keeping what it holds
      first. */
  accountTakeNewerWork(token: string): Promise<MovedAway>;
  /** Every run of continuing that waits on the user, whatever the account
      says of its session now. */
  accountContinueWaiting(): Promise<ContinueWaitingRun[]>;
  /** Answers the joining choice: `side` for the single records, and what
      to keep of each clash, both kept for one left out. */
  accountChoose(side: "account" | "thisMachine", kept: AccountKept[]): Promise<AccountOverview>;
  /** Approving or declining a change that no longer waits answers the
      overview as it is; an approval says whether it laid the change. */
  accountApprove(kind: string, id: string, digest: string): Promise<AccountApproved>;
  accountDecline(kind: string, id: string, digest: string): Promise<AccountOverview>;
  /** Takes back the answer to the change of `digest`, which waits again. */
  accountReopen(kind: string, id: string, digest: string): Promise<AccountOverview>;
  accountMetDismiss(kind: string, id: string): Promise<AccountOverview>;
  /** Removes a kept thing from this machine too. */
  accountKeptRemove(kind: string, id: string): Promise<AccountOverview>;
  /** Writes a kept thing back to the account. */
  accountKeptWriteBack(kind: string, id: string): Promise<AccountOverview>;
  /** The account key, once the operating system's check of who is at the
      machine passed; null when the user cancelled it. Where the system
      cannot ask, as on Linux without polkit, the call fails with
      `needs-password`; called again with the password the user signs in
      to the computer with, it checks that, failing with `wrong-password`
      when it is not theirs. Saving and copying answer the same way. */
  accountKeyShow(password?: string): Promise<string | null>;
  /** The account key made here, shown the once before it is kept, after
      the operating system's check; null when the check did not pass or
      the key was already kept. */
  accountKeyFirstShow(password?: string): Promise<string | null>;
  /** Saves the account key to a file the user picks, asking who is there
      first unless that was answered under a minute ago. With `first`, it
      saves only while the key made here is not yet kept. Answers whether
      it was saved. */
  accountKeySave(first: boolean, password?: string): Promise<boolean>;
  /** Puts the account key the core holds on the clipboard, marked for
      clipboard history to leave out where the system has such a mark.
      The user is asked first unless they answered the check within the
      minute. Answers whether it was copied. */
  accountKeyCopy(password?: string): Promise<boolean>;
  /** Clears the clipboard if it still holds the account key copied. */
  accountKeyCopyEnd(): Promise<void>;
  /** What the system says while it checks the password Chord asked for,
      such as to place a finger on the reader, with whether it said it as
      an error. */
  onAccountKeySaid(handler: (said: AccountKeySaid) => void): Promise<() => void>;
  /** The user has kept the account key made here. */
  accountKeyKept(): Promise<AccountOverview>;
  /** Joins the account with the key the user typed. */
  accountJoinKey(key: string): Promise<AccountKeyJoin>;
  /** Starts a pairing to join with, in place of any started before. While
      too many did not join, none starts and the overview says until when. */
  accountPairStart(): Promise<AccountOverview>;
  /** Ends the pairing started here, or forgets how it ended. */
  accountPairCancel(): Promise<AccountOverview>;
  /** Starts the account again from this machine, whose new key then waits
      to be shown. */
  accountReset(): Promise<AccountOverview>;
  /** Approves a machine asking to join with the code it shows. */
  accountRequestApprove(pairing: string, code: string): Promise<AccountOverview>;
  /** Turns a machine asking to join away. */
  accountRequestNotMe(pairing: string): Promise<AccountOverview>;
  /** Forgets an answer given here once the user has read how it ended. */
  accountAnswerDismiss(pairing: string): Promise<AccountOverview>;
  /** Shows a code for a phone to join with; one shown already goes on. */
  accountPhoneStart(): Promise<AccountOverview>;
  /** Hides the code, or forgets how adding a phone ended. */
  accountPhoneCancel(pairing: string): Promise<AccountOverview>;
  /** Adds the phone that asks, once the operating system's check of who is
      there passed; null when it did not. `password` as for
      `accountKeyShow`. */
  accountPhoneAdd(pairing: string, password?: string): Promise<AccountOverview | null>;
  /** Turns the phone that asks away. */
  accountPhoneNotMe(pairing: string): Promise<AccountOverview>;
  /** The machines a new account key would go to, and those it leaves out. */
  accountNewKeyPlan(): Promise<AccountPlanMachine[]>;
  /** Makes a new account key for the plan's machines but those taken out. */
  accountNewKeyMake(takeOut: string[]): Promise<AccountNewKeyMade>;
  /** The account overview changed. */
  onAccountChanged(handler: (overview: AccountOverview) => void): Promise<() => void>;
  /** The folders the app was asked to open from outside the window, from a
      terminal or a second launch, since it was last asked. */
  takeOpened(): Promise<string[]>;
  /** More folders are waiting for `takeOpened`. */
  onOpenRequested(handler: () => void): Promise<() => void>;

  /** Opens a tab for `owner`: a url, or none for a new tab the frontend
      draws its own page for. It becomes the owner's front tab, and shows
      at once only when that owner is the one on screen. `agent` marks a
      tab an agent opened. */
  browserOpen(
    url: string | null,
    owner: BrowserOwner,
    agent?: boolean,
  ): Promise<BrowserSnapshot>;
  /** Puts an owner's tabs on screen, or nobody's: the owner's front tab is
      the active one from then on. */
  browserFocus(owner: BrowserOwner | null): Promise<BrowserSnapshot>;
  /** Closes every tab an owner has. */
  browserCloseOwner(owner: BrowserOwner): Promise<BrowserSnapshot>;
  browserClose(id: number): Promise<BrowserSnapshot>;
  browserActivate(id: number): Promise<BrowserSnapshot>;
  /** Rejects with a plain reason meant to be shown: "enter an address",
      "not an address", or "only http and https addresses open here". */
  browserNavigate(id: number, address: string): Promise<void>;
  browserBack(id: number): Promise<void>;
  browserForward(id: number): Promise<void>;
  browserReload(id: number): Promise<void>;
  /** Navigates back to the tab's own url. */
  browserHome(id: number): Promise<void>;
  /** Lays the active tab's native view over a rectangle, in logical pixels
      relative to the window's viewport, and marks the browser as showing. */
  browserPlace(
    x: number,
    y: number,
    width: number,
    height: number,
  ): Promise<void>;
  /** Hides the active tab's native view and marks the browser as not
      showing. */
  browserHide(): Promise<void>;
  browserTabs(): Promise<BrowserSnapshot>;
  onBrowserTabs(
    handler: (snapshot: BrowserSnapshot) => void,
  ): Promise<() => void>;
  /** The chords the app claims, sent on load and whenever the keymap
      changes, so a native key monitor inside a tab's webview knows what to
      take back from the page. */
  browserKeys(chords: KeyChord[]): Promise<void>;
  /** A pointer went down inside a browser tab's webview: the keyboard is
      about to leave the app's own page, wherever it was, for the page the
      tab shows. */
  onBrowserFocused(handler: () => void): Promise<() => void>;
  /** The tab's page as text, with a ref on each element `browserClick` and
      `browserType` can reach. Null id means the active tab. */
  browserSnapshot(id: number | null): Promise<string>;
  /** Clicks the element a snapshot gave `ref` for. Rejects with a plain
      reason: "no such element; take a new snapshot" for a stale one. */
  browserClick(id: number | null, ref: string): Promise<void>;
  /** Types into the element a snapshot gave `ref` for, replacing what is
      there; with submit, an Enter follows and its form, if it has one, is
      submitted. */
  browserType(
    id: number | null,
    ref: string,
    text: string,
    submit: boolean,
  ): Promise<void>;
  /** The tab's console messages since the last call, then clears them. */
  browserConsole(id: number | null): Promise<BrowserConsoleEntry[]>;
  /** A screenshot of the tab, as the path of the PNG it was written to. */
  browserScreenshot(id: number | null): Promise<string>;
  /** Runs `script` as the body of an async function in the tab's page, and
      answers with its result, JSON encoded. */
  browserEval(id: number | null, script: string): Promise<string>;

  /** Sessions the agent already has on disk for this project, newest
      first, from the account whose configuration directory is given, or
      the agent's own. */
  transcripts(
    project: string,
    agent: HarnessId,
    configDir?: string,
  ): Promise<Transcript[]>;
  /** The same for several projects at once, one list each in the order
      given: the agent's directory is read once for all of them. */
  transcriptsMany(
    projects: string[],
    agent: HarnessId,
    configDir?: string,
  ): Promise<Transcript[][]>;
  /** What the agent calls a session now, for agents that keep that in an
      index of their own rather than in the terminal title. */
  sessionTitle(
    agent: HarnessId,
    id: string,
    configDir?: string,
  ): Promise<string | null>;

  /** The hooks go into the project; the server they point the agents at
      goes into the agents' state under every account given, as well as
      the agents' own. */
  hookStatus(project: string, accounts: AccountDirs[]): Promise<HookStatus>;
  /** The status of each project, in the order given, from one read of every
      account's state. A project on a machine that cannot be reached answers
      null. */
  hookStatusMany(
    projects: string[],
    accounts: AccountDirs[],
  ): Promise<(HookStatus | null)[]>;
  hookInstall(project: string, accounts: AccountDirs[]): Promise<HookStatus>;
  hookUninstall(project: string, accounts: AccountDirs[]): Promise<HookStatus>;

  gitStatus(root: string): Promise<ChangedFile[]>;
  /** The branches and recent commits a review can look at. */
  gitReviewTargets(root: string): Promise<ReviewTargets>;
  gitFiles(root: string): Promise<string[]>;
  /** The file tree's read: the status, and the listing when `all` is set,
      as what changed since the versions given. A core without it is read
      whole through `gitStatus` and `gitFiles`. */
  gitTree?(
    root: string,
    statusSince: number | null,
    filesSince: number | null,
    all: boolean,
  ): Promise<TreeRead>;
  /** Lines matching a query, in the changed files or in every file listed. */
  gitGrep(
    root: string,
    query: string,
    scope: "changed" | "all",
  ): Promise<GrepResult>;
  gitDiff(root: string, file: string): Promise<FileDiff>;
  /** The files a range of commits changed, counted as `gitStatus` counts. */
  gitRangeStatus(root: string, range: GitRange): Promise<ChangedFile[]>;
  /** One file's changes across a range of commits. */
  gitRangeDiff(root: string, range: GitRange, file: string): Promise<FileDiff>;
  gitContent(root: string, file: string): Promise<FileContent>;
  /** Starts watching a worktree, replacing whatever was watched before. */
  gitWatch(root: string): Promise<void>;
  onGitChanged(handler: (root: string) => void): Promise<() => void>;
  /** The files the viewer shows as they are on disk, on the machine the
      project is on, for the core there to watch where they are. Replaces
      the set; an empty one is none. */
  watchShown(project: string, files: string[]): Promise<void>;
  /** One of those files changed: the paths that did. */
  onShownChanged(handler: (files: string[]) => void): Promise<() => void>;

  /** A file of the working tree as text, for the editor. Fails with a
      sentence that can be shown as it is for a file that is missing,
      binary, not UTF-8 or too large. */
  fileRead(root: string, file: string): Promise<FileText>;
  /**
   * Writes a file of the working tree. With a stamp it writes only while
   * the disk still holds what that stamp names; with null only while
   * nothing is at the path, making the folders on the way; with
   * `overwrite` whatever is there. A disk that did not match is an answer,
   * not an error.
   */
  fileWrite(
    root: string,
    file: string,
    text: string,
    stamp: string | null,
    overwrite?: boolean,
  ): Promise<FileWritten>;
  /** Renames or moves a file or a folder of the working tree, making the
      folders on the way. Fails when something is already at `to`. */
  pathRename(root: string, from: string, to: string): Promise<void>;
  /** Deletes a file, or a folder and everything in it. */
  pathDelete(root: string, path: string): Promise<void>;
  /** Shows a path of this machine in the platform's file manager. */
  revealPath(path: string): Promise<void>;
  /** Puts text on the system clipboard. */
  copyText(text: string): Promise<void>;
  /** Puts an image on the system clipboard, as `width` by `height` pixels
      of RGBA bytes. */
  copyImage(rgba: Uint8Array, width: number, height: number): Promise<void>;

  /** Whether the editor holds unsaved edits, for the core to ask before
      the window closes or the app quits while it does. */
  setUnsaved(unsaved: boolean): Promise<void>;
  /** Whether a session is working on a turn or a shell is open, for the
      core to hold the window's close or the app's quit while one is, and
      ask. A session open at rest does not count. */
  setRunning(running: boolean): Promise<void>;
  /** The core held back the window's close or the app's quit to ask. */
  onLeaveRequested(
    handler: (ask: { kind: "window" | "quit"; generation: number }) => void,
  ): Promise<() => void>;
  /** The question is up. Without this soon after asking, the core lets the
      window go, so a page that cannot answer never keeps it open. */
  leaveHeard(generation: number): Promise<void>;
  /** The user's answer: close the window, or quit, after all. */
  leaveConfirmed(kind: "window" | "quit"): Promise<void>;
  /** The app begins to end with sessions running, which it stops next. */
  onAppEnding(handler: () => void): Promise<() => void>;
  /** An item of the app's own File menu was chosen, by its action. */
  onMenuAction(handler: (action: string) => void): Promise<() => void>;
  /** The chord table, for the menu items that do what an action does to
      show and answer that action's chord. */
  menuKeys(table: Record<string, KeyChord>): Promise<void>;
  /** Which of the File menu's items can act, by action. */
  menuEnabled(state: Record<string, boolean>): Promise<void>;
  /** What the File menu's items are called, by action: Close names what
      it would close. */
  menuText(state: Record<string, string>): Promise<void>;

  /** Directories under a path on the target, or under its home for "". */
  remoteDirs(target: string, path: string): Promise<RemoteDirs>;
  /** Where the relay stands, and the account's other machines. */
  relayMachines(): Promise<RelayMachines>;
  /** Reads the account again and asks which machines are there; what
      comes of it arrives through `onRelayChanged`. */
  relayLook(): Promise<void>;
  /** Opens one of the account's machines by its device id: `host` is the
      `chord://<machine>` it is reached as. */
  relayOpen(device: string): Promise<{ host: string; version: string }>;
  /** Asks one of the account's machines, by its device id, to update its
      chord-remote to the latest of its channel and start it, which stops
      what runs there: `updated` is the version put there, `current` the
      one it already ran, and `desktop` says it is a desktop, which updates
      itself and is not updated from here. */
  relayUpdate(device: string): Promise<{ updated?: string; current?: string; desktop?: true }>;
  /** Where the relay stands or which machines are there changed. */
  onRelayChanged(handler: () => void): Promise<() => void>;
  /** Whether other machines may open this one, and who is attached. */
  hostingState(): Promise<HostingState>;
  /** Lets the account's other machines open this one, or closes it to
      them, ending what they have open here. */
  hostingSet(open: boolean): Promise<void>;
  /** Whether to keep the machine awake while another is attached. */
  hostingKeepAwake(on: boolean): Promise<void>;
  /** Closes what a machine attached has open here now. */
  hostingDisconnect(device: string): Promise<void>;
  /** Whether other machines may open this one, or who is attached,
      changed. */
  onHostingChanged(handler: () => void): Promise<() => void>;
  /** Lets go of a host, leaving its sessions running there. */
  remoteDisconnect(target: string): Promise<void>;
  /** Tries a host whose connection was lost, or let go of, again now. */
  remoteRetry(host: string): Promise<void>;
  /** Stops every session and terminal on a host. */
  remoteStopSessions(host: string): Promise<void>;
  /** Starts the daemon on a host again on the newer build the machine
      has: every session and terminal there stops, and the window hears
      the host lost and back. */
  remoteRestart(host: string): Promise<void>;
  /** Asks the daemon on a connected host to step aside for the newer
      build there, where it runs nothing. Says whether it did. */
  remoteRetire(host: string): Promise<boolean>;
  /** What the latest opening of each host heard of its daemon this run,
      for a window that starts later. */
  remoteDaemons(): Promise<RemoteDaemon[]>;
  /** What each opening of a host heard of its daemon. */
  onRemoteDaemon(handler: (seen: RemoteDaemon) => void): Promise<() => void>;
  /** Where each host that is not connected stands, as `remote_state`
      last said, for a window that starts while one is away. */
  remoteStates(): Promise<RemoteState[]>;
  /** Where a host's connection stands, each time that moves. */
  onRemoteState(handler: (state: RemoteState) => void): Promise<() => void>;
  /** A session or a terminal on a machine was stopped for being idle. */
  onIdleStopped(handler: (stopped: IdleStopped) => void): Promise<() => void>;
  /** A remote terminal's bytes jumped past the earlier ones, which the
      machine no longer keeps: by the pty's id. */
  onPtyTruncated(handler: (id: string) => void): Promise<() => void>;
  /** Every session and terminal a connected machine runs, with what its
      start said of it; none for a machine not connected. */
  remoteRunning(host: string): Promise<RunningEntry[]>;
  /** This app as a client of the machines it reaches. */
  remoteClient(): Promise<By>;
  /** A session or terminal started on a connected machine, by any
      computer. */
  onStarted(handler: (entry: RunningEntry) => void): Promise<() => void>;
  /** Which computers are connected to a machine, each time that changes. */
  onClients(handler: (news: ClientsNews) => void): Promise<() => void>;
}

/**
 * Normalises whatever the channel hands us into bytes.
 *
 * Tauri sends `InvokeResponseBody::Raw` over the raw IPC path, and the exact
 * JavaScript shape is not something the docs pin down: it can arrive as an
 * ArrayBuffer, as a typed array, or as a plain array of numbers depending on
 * the platform's IPC transport. Accepting all three costs a few lines and
 * removes a class of platform-specific bug.
 */
export function toBytes(payload: unknown): Uint8Array {
  if (payload instanceof Uint8Array) return payload;
  if (payload instanceof ArrayBuffer) return new Uint8Array(payload);
  if (ArrayBuffer.isView(payload)) {
    const view = payload as ArrayBufferView;
    return new Uint8Array(view.buffer, view.byteOffset, view.byteLength);
  }
  if (Array.isArray(payload)) return Uint8Array.from(payload as number[]);
  return new Uint8Array();
}

const tauriCore: Core = {
  harnesses: (path) => invoke<HarnessDescriptor[]>("agent_harnesses", { path: path ?? null }),
  detect: (agent) => invoke<DetectReport>("agent_detect", { id: agent }),
  setupChecks: (fresh) => invoke<Setup>("setup_checks", { fresh: fresh ?? false }),
  manifestHarnesses: () => invoke<ManifestHarness[]>("manifest_harnesses"),
  manifestHarnessSet: (file, on, hash) => invoke<void>("manifest_harness_set", { file, on, hash }),
  manifestHarnessRemove: (file, hash) => invoke<void>("manifest_harness_remove", { file, hash }),
  manifestFolder: () => invoke<string>("manifest_folder"),
  manifestCheck: (fields, replaces, today) =>
    invoke<ManifestChecked>("manifest_check", { fields, replaces, today }),
  manifestWrite: (file, text, hash, previous) =>
    invoke<void>("manifest_write", { file, text, hash, previous }),
  manifestUndo: (file, hash, previous) => invoke<void>("manifest_undo", { file, hash, previous }),
  welcomeContinue: (motion, answered) =>
    invoke("welcome_continue", { motion: motion ?? false, answered: answered ?? false }),
  welcomeShow: () => invoke("welcome_show"),
  aboutOpen: () => invoke("about_open"),
  aboutInfo: () => invoke<AboutInfo>("about_info"),

  async pickProject() {
    const chosen = await openDialog({
      directory: true,
      multiple: false,
      title: "Open project",
    });
    return typeof chosen === "string" ? chosen : null;
  },

  async pickFiles() {
    const chosen = await openDialog({ multiple: true, title: "Attach files" });
    if (chosen === null) return [];
    return Array.isArray(chosen) ? chosen : [chosen];
  },

  async pickSavePath(name) {
    const chosen = await saveDialog({
      title: "Save image",
      defaultPath: await join(await downloadDir(), name),
    });
    return typeof chosen === "string" ? chosen : null;
  },

  copyFile: (from, to) => invoke<void>("copy_file", { from, to }),

  projectInfo: (path) => invoke<ProjectInfo>("project_info", { path }),

  async setWindowTitle(title) {
    await getCurrentWindow().setTitle(title);
  },

  openUrl: (url) => openWithSystem(url),

  async windowControl(action) {
    const window = getCurrentWindow();
    if (action === "minimize") await window.minimize();
    else if (action === "maximize") await window.toggleMaximize();
    else await window.close();
  },

  openAppMenu: () => invoke("app_menu"),
  controlsCentre: (centre) => invoke("controls_centre", { centre }),
  emojiPalette: () => invoke("emoji_palette"),
  async cursorInWindow() {
    const at = await invoke<[number, number] | null>("cursor_in_window");
    return at === null ? null : { x: at[0], y: at[1] };
  },
  async onFullScreen(handler) {
    return listen<boolean>("full_screen", (event) => handler(event.payload));
  },

  async setBadge(count) {
    await getCurrentWindow().setBadgeCount(count === null ? undefined : count);
  },

  notify: (title, body, id) => invoke("notice_show", { id, title, body }),
  unnotify: (id) => invoke("notice_clear", { id }),
  async onNoticeClicked(handler) {
    return listen<string>("notice_clicked", (event) => handler(event.payload));
  },
  async onWindowFocus(handler) {
    return getCurrentWindow().onFocusChanged((event) => handler(event.payload));
  },

  async chime() {
    playChime();
  },

  async spawn(options, onOutput) {
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => onOutput(toBytes(message));
    return invoke<Spawned>("pty_spawn", { ...options, onOutput: channel });
  },

  async spawnShell(options, onOutput) {
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => onOutput(toBytes(message));
    return invoke<string>("pty_shell", { ...options, onOutput: channel });
  },
  async ptyReattach(id, onOutput) {
    const channel = new Channel<unknown>();
    channel.onmessage = (message) => onOutput(toBytes(message));
    return (await invoke<PtyEnd | null>("pty_reattach", { id, onOutput: channel })) ?? null;
  },

  integratedStart: (options) =>
    invoke<IntegratedStarted>("integrated_start", { ...options }),
  integratedTrust: (options) => invoke<void>("integrated_trust", { ...options }),
  signIn: (options) => invoke<SignInOutcome>("sign_in", { ...options }),
  signInCancel: (id) => invoke<boolean>("sign_in_cancel", { id }),
  integratedSend: (id, message, text, images, answering) =>
    invoke<void>("integrated_send", { id, message, text, images: images ?? [], answering: answering ?? [] }),
  integratedInterrupt: (id) => invoke<void>("integrated_interrupt", { id }),
  integratedSendNow: (id) => invoke<IntegratedSentNow>("integrated_send_now", { id }),
  integratedWithdraw: (id, message) => invoke<void>("integrated_withdraw", { id, message }),
  integratedRun: (id, command, text, offered) => invoke<void>("integrated_run", { id, command, text, offered }),
  integratedStopCommand: (id, command) => invoke<void>("integrated_stop_command", { id, command }),
  integratedCompact: (id, instructions) =>
    invoke<void>("integrated_compact", { id, instructions: instructions ?? null }),
  integratedReview: (id, target) => invoke<void>("integrated_review", { id, target }),
  integratedSignIn: (id, server) => invoke<string>("integrated_sign_in", { id, server }),
  integratedAnswer: (id, request, choice, message) =>
    invoke<void>("integrated_answer", {
      id,
      request,
      choice,
      message: message ?? null,
    }),
  integratedReply: (id, request, answers) =>
    invoke<void>("integrated_reply", { id, request, answers }),
  integratedConfigure: (id, settings) =>
    invoke<IntegratedRunsOn>("integrated_configure", {
      id,
      model: settings.model ?? null,
      mode: settings.mode ?? null,
      effort: settings.effort ?? null,
      readsOnly: settings.readsOnly ?? null,
      ...(settings.agent === undefined ? {} : { agent: settings.agent }),
    }),
  integratedSnapshot: (id) => invoke<IntegratedSnapshot>("integrated_snapshot", { id }),
  integratedHistory: (options) =>
    invoke<IntegratedHistory | null>("integrated_history", { ...options }),
  historyImages: (of, refs) => invoke<(IntegratedImage | null)[]>("history_images", { ...of, refs }),
  installedAgents: (project, account) =>
    invoke<InstalledAgent[]>("installed_agents", { project, account }),
  harnessModels: (agent, project, configDir) => invoke<HarnessModels>("harness_models", { agent, project, configDir }),
  harnessProfiles: (agent, project, configDir) => invoke<NamedProfile[]>("harness_profiles", { agent, project, configDir }),
  accountsHere: (agent, project, accounts) => invoke<string[]>("accounts_here", { agent, project, accounts }),
  accountLimits: (options) =>
    invoke<Extract<IntegratedEventBody, { type: "limits" }> | LimitsTold | null>("account_limits", { ...options }),
  refreshLimits: (options) => invoke<LimitsTold | null>("refresh_limits", { ...options }),
  integratedRewindPoints: (id) => invoke<IntegratedPoints>("integrated_rewind_points", { id }),
  integratedRewindPreview: (id, message) =>
    invoke<IntegratedPreview>("integrated_rewind_preview", { id, message }),
  integratedRewind: (id, message, what) =>
    invoke<IntegratedWentBack>("integrated_rewind", {
      id,
      message,
      conversation: what.conversation,
      files: what.files,
    }),
  integratedRewindUndo: (id) => invoke<IntegratedWentBack>("integrated_rewind_undo", { id }),
  integratedHeld: (options) => invoke<boolean>("integrated_held", { ...options }),
  integratedStop: (id) => invoke<void>("integrated_stop", { id }),
  async onIntegratedEvent(handler) {
    return listen<IntegratedEvent>("integrated_event", (event) =>
      handler(event.payload),
    );
  },

  write: (id, data) => invoke("pty_write", { id, data }),
  resize: (id, cols, rows, active = false) =>
    invoke<PtySize | null>("pty_resize", { id, cols, rows, active }),
  async onPtySized(handler) {
    return listen<PtySized>("pty_sized", (event) => handler(event.payload));
  },
  kill: (id) => invoke("pty_kill", { id }),
  ptyCwd: (id) => invoke<string | null>("pty_cwd", { id }),
  ptyProcesses: (id) => invoke<Process[]>("pty_processes", { id }),
  stopProcess: (id, pid) => invoke<void>("pty_stop_process", { id, pid }),
  pluginSources: () => invoke<PluginSource[]>("plugin_sources"),
  pluginAdd: (location, reference) =>
    invoke<PluginSource>("plugin_add", { location, reference }),
  pluginFetch: (id) => invoke<PluginSource>("plugin_fetch", { id }),
  pluginRemove: (id) => invoke<void>("plugin_remove", { id }),
  pluginCheck: (id) => invoke<string | null>("plugin_check", { id }),
  pluginUpdate: (id) => invoke<PluginSource>("plugin_update", { id }),
  pluginEnable: (id, name, on) =>
    invoke<PluginSource>("plugin_enable", { id, name, on }),
  pluginProjects: (paths) => invoke<void>("plugin_projects", { paths }),
  async onPluginState(handler) {
    return listen<PluginStateEvent>("plugin_state", (event) =>
      handler(event.payload),
    );
  },
  async onPluginSection(handler) {
    return listen<PluginSectionEvent>("plugin_section", (event) =>
      handler(event.payload),
    );
  },
  async onPluginNotice(handler) {
    return listen<PluginNoticeEvent>("plugin_notice", (event) =>
      handler(event.payload),
    );
  },
  async onPluginNotify(handler) {
    return listen<PluginNotifyEvent>("plugin_notify", (event) =>
      handler(event.payload),
    );
  },
  async onPluginMark(handler) {
    return listen<PluginMarkEvent>("plugin_mark", (event) =>
      handler(event.payload),
    );
  },
  async onPluginOpenUrl(handler) {
    return listen<PluginOpenUrlEvent>("plugin_open_url", (event) =>
      handler(event.payload),
    );
  },
  async onPluginHears(handler) {
    return listen<PluginHearsEvent>("plugin_hears", (event) =>
      handler(event.payload),
    );
  },
  pluginAction: (request) => invoke<void>("plugin_action", { ...request }),
  async onPluginPalette(handler) {
    return listen<PluginPaletteEvent>("plugin_palette", (event) =>
      handler(event.payload),
    );
  },
  pluginPalettePick: (request) =>
    invoke<void>("plugin_palette_pick", { ...request }),
  async onPluginView(handler) {
    return listen<PluginViewEvent>("plugin_view", (event) =>
      handler(event.payload),
    );
  },
  async onPluginViewData(handler) {
    return listen<PluginViewDataEvent>("plugin_view_data", (event) =>
      handler(event.payload),
    );
  },
  pluginViewMessage: (request) =>
    invoke<void>("plugin_view_message", { ...request }),
  async onPluginStart(handler) {
    return listen<PluginStartEvent>("plugin_start", (event) =>
      handler(event.payload),
    );
  },
  async onPluginSend(handler) {
    return listen<PluginSendEvent>("plugin_send", (event) =>
      handler(event.payload),
    );
  },
  pluginSent: (project, request, outcome) =>
    invoke<void>("plugin_sent", { project, request, outcome }),
  async onPluginTell(handler) {
    return listen<PluginTellEvent>("plugin_tell", (event) =>
      handler(event.payload),
    );
  },
  pluginTold: (project, request, outcome) =>
    invoke<void>("plugin_told", { project, request, outcome }),
  async onPluginHeard(handler) {
    return listen<PluginHeardEvent>("plugin_heard", (event) =>
      handler(event.payload),
    );
  },
  pluginSessionsTold: (project, sessions) =>
    invoke<string[]>("plugin_sessions_told", { project, sessions }),
  pluginStartSettled: (project, request, started) =>
    invoke<void>("plugin_start_settled", { project, request, started }),

  async onSessionEnded(handler) {
    return listen<SessionEnded>("session_ended", (event) =>
      handler(event.payload),
    );
  },

  async onSessionIdentified(handler) {
    return listen<SessionIdentified>("session_identified", (event) =>
      handler(event.payload),
    );
  },

  async onSessionEvent(handler) {
    return listen<SessionEvent>("session_event", (event) =>
      handler(event.payload),
    );
  },
  async onShowRequest(handler) {
    return listen<ShowRequest>("show_request", (event) =>
      handler(event.payload),
    );
  },
  async onPresentRequest(handler) {
    return listen<PresentRequest>("present_request", (event) =>
      handler(event.payload),
    );
  },
  notesKept: (project, token, page) => invoke<NotesKept>("notes_kept", { project, token, page }),
  notesBriefing: (project, token) => invoke<string | null>("notes_briefing", { project, token }),
  notesForget: (project, tokens) => invoke<void>("notes_forget", { project, tokens }),
  runEnd: (project, token) => invoke<boolean>("run_end", { project, token }),
  teamsInUse: (project) => invoke<Team[]>("teams_in_use", { project }),
  teamCheck: (project, draft, editing, folders) =>
    invoke<TeamProblem[]>("team_check", { project, draft, editing, folders }),
  runState: (project, token) => invoke<RunState | null>("run_state", { project, token }),
  runWaive: (project, token, gate, reason, seen) =>
    invoke<RunWaiver>("run_waive", { project, token, gate, reason, seen }),
  runAllowRound: (project, token, gate, seen) =>
    invoke<RunAllowance[]>("run_allow_round", { project, token, gate, seen }),
  async onRunChanged(handler) {
    return listen<{ lead: string }>("run_changed", (event) => handler(event.payload));
  },
  usageLog: (project, token, entry, transcript) =>
    invoke<void>("usage_log", { project, token, entry, transcript: transcript ?? null }),
  goingOn: (options) => invoke<GoingOn>("going_on", { ...options }),
  readMedia: (path) => invoke<Media>("read_media", { path }),
  keepMedia: (files, project) =>
    invoke<(string | null)[]>("keep_media", { files, project }),
  forgetMedia: (files) => invoke<void>("forget_media", { files }),
  mediaGone: (files) => invoke<boolean[]>("media_gone", { files }),
  readDocumentImage: (root, document, file) =>
    invoke<Media>("read_document_image", { root, document, file }),
  fetchWebImage: (address) => invoke<Media>("fetch_web_image", { address }),
  fileInfo: (path) => invoke<FileInfo>("file_info", { path }),
  pageFilesBase: (page) => invoke<string>("page_files_base", { page }),
  checkPageFile: (page, file) =>
    invoke<{ mime: string; size: number }>("check_page_file", { page, file }),
  pageFrame: (html, drawing) => invoke<string>("page_frame", { html, drawing: drawing ?? null }),
  pageAnyhow: (page, root) =>
    invoke<{ folder: string[]; files: AnyhowFile[] }>("page_anyhow", { page, root }),
  pageFilesAnyhow: (page, root, shown) =>
    invoke<{ base: string; files: AnyhowFile[] }>("page_files_anyhow", { page, root, shown }),
  forgetPageFrame: (address) => invoke<void>("forget_page_frame", { address }),
  forgetPageFiles: (base) => invoke<void>("forget_page_files", { base }),
  async onDiffRequest(handler) {
    return listen<DiffRequest>("diff_request", (event) =>
      handler(event.payload),
    );
  },
  setSelection: (project, selection) =>
    invoke<void>("set_selection", { project, selection }),
  async onTerminalRequest(handler) {
    return listen<TerminalRequest>("terminal_request", (event) =>
      handler(event.payload),
    );
  },
  async onNotifyRequest(handler) {
    return listen<NotifyRequest>("notify_request", (event) =>
      handler(event.payload),
    );
  },
  async onNameRequest(handler) {
    return listen<NameRequest>("name_request", (event) =>
      handler(event.payload),
    );
  },
  async onConductRequest(handler) {
    return listen<ConductRequest>("conduct_request", (event) =>
      handler(event.payload),
    );
  },
  async onConductCancel(handler) {
    return listen<ConductCancel>("conduct_cancel", (event) =>
      handler(event.payload),
    );
  },
  conductAnswer: (id, cwd, content, error) =>
    invoke<void>("conduct_answer", { id, cwd, content, error }),
  conductAsking: (id, cwd, asking) =>
    invoke<void>("conduct_asking", { id, cwd, asking }),
  async onConductAsking(handler) {
    return listen<ConductAsking>("conduct_asking", (event) =>
      handler(event.payload),
    );
  },
  async onBrowserRequest(handler) {
    return listen<BrowserRequest>("browser_request", (event) =>
      handler(event.payload),
    );
  },
  browserAnswer: (id, cwd, content, error) =>
    invoke<void>("browser_answer", { id, cwd, content, error }),
  async onSettingsRequest(handler) {
    return listen<SettingsRequest>("settings_request", (event) =>
      handler(event.payload),
    );
  },
  settingsAnswer: (id, cwd, content, error) =>
    invoke<void>("settings_answer", { id, cwd, content, error }),
  async onSecretRequest(handler) {
    return listen<SecretRequest>("secret_request", (event) => handler(event.payload));
  },
  async onSecretCancel(handler) {
    return listen<{ id: string }>("secret_cancel", (event) => handler(event.payload));
  },
  async onSecretsChanged(handler) {
    return listen<SecretsChanged>("secrets_changed", (event) => handler(event.payload));
  },
  secretGive: (id, cwd, value) => invoke<void>("secret_give", { id, cwd, value }),
  secretForget: (cwd, session, name) => invoke<void>("secret_forget", { cwd, session, name }),
  secretNames: (cwd) => invoke<Record<string, string[]>>("secret_names", { cwd }),
  secretSwap: (cwd, session, text) =>
    invoke<{ text: string; names: string[] }>("secret_swap", { cwd, session, text }),
  worktreeAdd: (project, name, accounts) =>
    invoke<string>("worktree_add", { project, name, accounts }),
  takeWork: (from, into, name, uncommitted, message) =>
    invoke<TakenWork>("take_work", { from, into, name, uncommitted, message }),
  orchestratorDir: () => invoke<string>("orchestrator_dir"),
  chatsDir: () => invoke<ChatsFolder>("chats_dir"),
  worktrees: (project, names) => invoke<Worktree[]>("worktrees", { project, names }),
  worktreeRemove: (project, name, accounts) =>
    invoke<void>("worktree_remove", { project, name, accounts }),

  async onOpenSettings(handler) {
    return listen("open_settings", () => handler());
  },
  settingsGet: () => invoke<StoredSettings>("settings_get"),
  settingsSet: (change) => invoke<Settings>("settings_set", { change }),
  settingsHandOver: (held) => invoke<StoredSettings>("settings_hand_over", { held }),
  async onSettingsChanged(handler) {
    return listen<Settings>("settings_changed", (event) =>
      handler(event.payload),
    );
  },
  async onSettingsMissing(handler) {
    return listen("settings_missing", () => handler());
  },
  sessionStoreGet: (project) =>
    invoke<StoredSessionStore>("session_store_get", { project }),
  sessionStoreHandOver: (project, held) =>
    invoke<StoredSessionStore>("session_store_hand_over", { project, held }),
  sessionStoreUpdate: (project, change, baseVersion) =>
    invoke<SessionStoreUpdateOutcome>("session_store_update", { project, change, baseVersion }),
  async onSessionStoreChanged(handler) {
    return listen<SessionStoreChanged>("session_store_changed", (event) =>
      handler(event.payload),
    );
  },
  goalSet: (target, objective, budget) =>
    invoke<SessionGoal>("goal_set", { ...target, session: target.session ?? null, objective, budget: budget ?? null }),
  goalClear: (target, generation) =>
    invoke<boolean>("goal_clear", { ...target, session: target.session ?? null, generation }),
  goalPause: (target, generation) =>
    invoke<SessionGoal>("goal_pause", { ...target, session: target.session ?? null, generation }),
  goalResume: (target, generation) =>
    invoke<SessionGoal>("goal_resume", { ...target, session: target.session ?? null, generation }),
  goalBudget: (target, generation, budget) =>
    invoke<SessionGoal>("goal_budget", { ...target, session: target.session ?? null, generation, budget }),
  async onGoalChanged(handler) {
    return listen<GoalChanged>("goal_changed", (event) => handler(event.payload));
  },
  async onGoalCleared(handler) {
    return listen<GoalCleared>("goal_cleared", (event) => handler(event.payload));
  },
  stylesGet: () => invoke<UserStyles>("styles_get"),
  stylesSet: (css) => invoke<UserStyles>("styles_set", { css }),
  async onStylesChanged(handler) {
    return listen<UserStyles>("user_styles_changed", (event) =>
      handler(event.payload),
    );
  },
  accountOverview: () => invoke<AccountOverview>("account_overview"),
  accountSignIn: () => invoke<AccountOverview>("account_sign_in"),
  accountSignInCancel: () => invoke<void>("account_sign_in_cancel"),
  accountSignOut: () => invoke<AccountSignOut>("account_sign_out"),
  accountSignOutEverywhere: () => invoke<AccountEverywhere>("account_sign_out_everywhere"),
  accountDelete: (login) => invoke<AccountDeleted>("account_delete", { login }),
  accountExport: (day) => invoke<AccountExported | null>("account_export", { day }),
  accountExportCancel: () => invoke<void>("account_export_cancel"),
  async onAccountExportProgress(handler) {
    return listen<AccountExportProgress>("account_export_progress", (event) => handler(event.payload));
  },
  accountMachines: () => invoke<AccountMachine[]>("account_machines"),
  accountMachineRemove: (id) => invoke<AccountMachineRemoved>("account_machine_remove", { id }),
  accountMachineRename: (name) => invoke<AccountMachine[]>("account_machine_rename", { name }),
  accountSwitch: (part, on) => invoke<AccountOverview>("account_switch", { part, on }),
  accountSessionsHere: (rows) => invoke<void>("account_sessions_here", { rows }),
  sessionsHeldRead: (project, token, turn) => invoke<void>("sessions_held_read", { project, token, turn }),
  async onSessionsHeldRead(handler) {
    return listen<SessionsHeldRead>("sessions_held_read", (event) => handler(event.payload));
  },
  async onSessionsHeld(handler) {
    return listen<SessionsHeldChanges>("sessions_held", (event) => handler(event.payload));
  },
  accountSessionsGone: (tokens) => invoke<void>("account_sessions_gone", { tokens }),
  accountElsewhereBriefing: (token) => invoke<string>("account_elsewhere_briefing", { token }),
  accountContinueChecks: (token, folders, into, account) =>
    invoke<ContinueChecks>("account_continue_checks", { token, folders, into, account }),
  accountContinue: (choice, attempt) => invoke<ContinueOutcome>("account_continue", { choice, attempt }),
  accountContinueCancel: (attempt) => invoke<void>("account_continue_cancel", { attempt }),
  async onAccountContinueProgress(handler) {
    return listen<ContinueProgress>("account_continue_progress", (event) => handler(event.payload));
  },
  accountContinueClaim: (token) => invoke<ContinueOutcome>("account_continue_claim", { token }),
  accountContinueUndo: (token) => invoke<ContinueUndone>("account_continue_undo", { token }),
  accountContinueForget: (token) => invoke<void>("account_continue_forget", { token }),
  accountTakeNewerWork: (token) => invoke<MovedAway>("account_take_newer_work", { token }),
  accountContinueWaiting: () => invoke<ContinueWaitingRun[]>("account_continue_waiting"),
  accountProjectSync: (identity, name, on) =>
    invoke<AccountOverview>("account_project_sync", { identity, name, on }),
  accountProjectNever: (identity, never) =>
    invoke<AccountOverview>("account_project_never", { identity, never }),
  accountStorage: (includeStreams = false) =>
    invoke<AccountStorage>("account_storage", { includeStreams }),
  accountStorageRetention: (days) => invoke<AccountStorage>("account_storage_retention", { days }),
  accountStorageEvict: (olderThan) => invoke<AccountStorage>("account_storage_evict", { olderThan }),
  accountChoose: (side, kept) => invoke<AccountOverview>("account_choose", { side, kept }),
  accountApprove: (kind, id, digest) =>
    invoke<AccountApproved>("account_approve", { kind, id, digest }),
  accountDecline: (kind, id, digest) =>
    invoke<AccountOverview>("account_decline", { kind, id, digest }),
  accountReopen: (kind, id, digest) =>
    invoke<AccountOverview>("account_reopen", { kind, id, digest }),
  accountMetDismiss: (kind, id) => invoke<AccountOverview>("account_met_dismiss", { kind, id }),
  accountKeptRemove: (kind, id) => invoke<AccountOverview>("account_kept_remove", { kind, id }),
  accountKeptWriteBack: (kind, id) => invoke<AccountOverview>("account_kept_write_back", { kind, id }),
  accountKeyShow: (password) => invoke<string | null>("account_key_show", { password }),
  accountKeyFirstShow: (password) => invoke<string | null>("account_key_first_show", { password }),
  accountKeySave: (first, password) => invoke<boolean>("account_key_save", { first, password }),
  accountKeyCopy: (password) => invoke<boolean>("account_key_copy", { password }),
  accountKeyCopyEnd: () => invoke<void>("account_key_copy_end"),
  async onAccountKeySaid(handler) {
    return listen<AccountKeySaid>("account_key_said", (event) => handler(event.payload));
  },
  accountKeyKept: () => invoke<AccountOverview>("account_key_kept"),
  accountJoinKey: (key) => invoke<AccountKeyJoin>("account_join_key", { key }),
  accountPairStart: () => invoke<AccountOverview>("account_pair_start"),
  accountPairCancel: () => invoke<AccountOverview>("account_pair_cancel"),
  accountReset: () => invoke<AccountOverview>("account_reset"),
  accountRequestApprove: (pairing, code) =>
    invoke<AccountOverview>("account_request_approve", { pairing, code }),
  accountRequestNotMe: (pairing) => invoke<AccountOverview>("account_request_not_me", { pairing }),
  accountAnswerDismiss: (pairing) => invoke<AccountOverview>("account_answer_dismiss", { pairing }),
  accountPhoneStart: () => invoke<AccountOverview>("account_phone_start"),
  accountPhoneCancel: (pairing) => invoke<AccountOverview>("account_phone_cancel", { pairing }),
  accountPhoneAdd: (pairing, password) =>
    invoke<AccountOverview | null>("account_phone_add", { pairing, password }),
  accountPhoneNotMe: (pairing) => invoke<AccountOverview>("account_phone_not_me", { pairing }),
  accountNewKeyPlan: () => invoke<AccountPlanMachine[]>("account_new_key_plan"),
  accountNewKeyMake: (takeOut) => invoke<AccountNewKeyMade>("account_new_key_make", { takeOut }),
  async onAccountChanged(handler) {
    return listen<AccountOverview>(ACCOUNT_CHANGED, (event) => handler(event.payload));
  },
  takeOpened: () => invoke<string[]>("take_opened"),
  async onOpenRequested(handler) {
    return listen("open_requested", () => handler());
  },

  browserOpen: (url, owner, agent = false) =>
    invoke<BrowserSnapshot>("browser_open", { url, owner, agent }),
  browserFocus: (owner) =>
    invoke<BrowserSnapshot>("browser_focus", { owner }),
  browserCloseOwner: (owner) =>
    invoke<BrowserSnapshot>("browser_close_owner", { owner }),
  browserClose: (id) => invoke<BrowserSnapshot>("browser_close", { id }),
  browserActivate: (id) => invoke<BrowserSnapshot>("browser_activate", { id }),
  browserNavigate: (id, address) =>
    invoke<void>("browser_navigate", { id, address }),
  browserBack: (id) => invoke<void>("browser_back", { id }),
  browserForward: (id) => invoke<void>("browser_forward", { id }),
  browserReload: (id) => invoke<void>("browser_reload", { id }),
  browserHome: (id) => invoke<void>("browser_home", { id }),
  browserPlace: (x, y, width, height) =>
    invoke<void>("browser_place", { x, y, width, height }),
  browserHide: () => invoke<void>("browser_hide"),
  browserTabs: () => invoke<BrowserSnapshot>("browser_tabs"),
  async onBrowserTabs(handler) {
    return listen<BrowserSnapshot>("browser_tabs", (event) =>
      handler(event.payload),
    );
  },
  browserKeys: (chords) => invoke<void>("browser_keys", { chords }),
  async onBrowserFocused(handler) {
    return listen("browser_focused", () => handler());
  },
  browserSnapshot: (id) => invoke<string>("browser_snapshot", { id }),
  browserClick: (id, ref) => invoke<void>("browser_click", { id, ref }),
  browserType: (id, ref, text, submit) =>
    invoke<void>("browser_type", { id, ref, text, submit }),
  browserConsole: (id) =>
    invoke<BrowserConsoleEntry[]>("browser_console", { id }),
  browserScreenshot: (id) => invoke<string>("browser_screenshot", { id }),
  browserEval: (id, script) => invoke<string>("browser_eval", { id, script }),

  async onFileDrag(handler) {
    return getCurrentWebview().onDragDropEvent((event) => {
      const drag = event.payload;
      if (drag.type === "leave") {
        handler({ type: "leave" });
        return;
      }
      // Tauri reports physical pixels; the DOM thinks in CSS pixels.
      const scale = window.devicePixelRatio || 1;
      const x = drag.position.x / scale;
      const y = drag.position.y / scale;
      if (drag.type === "drop")
        handler({ type: "drop", paths: drag.paths, x, y });
      else handler({ type: "over", x, y });
    });
  },

  transcripts: (project, agent, configDir) =>
    invoke<Transcript[]>("sessions_list", { project, agent, configDir }),
  transcriptsMany: (projects, agent, configDir) =>
    invoke<Transcript[][]>("sessions_list_many", {
      projects,
      agent,
      configDir,
    }),
  sessionTitle: (agent, id, configDir) =>
    invoke<string | null>("session_title", { agent, id, configDir }),

  hookStatus: (project, accounts) =>
    invoke<HookStatus>("hook_status", { project, accounts }),
  hookStatusMany: (projects, accounts) =>
    invoke<(HookStatus | null)[]>("hook_status_many", { projects, accounts }),
  hookInstall: (project, accounts) =>
    invoke<HookStatus>("hook_install", { project, accounts }),
  hookUninstall: (project, accounts) =>
    invoke<HookStatus>("hook_uninstall", { project, accounts }),

  gitStatus: (root) => invoke<ChangedFile[]>("git_status", { root }),
  gitReviewTargets: (root) => invoke<ReviewTargets>("git_review_targets", { root }),
  gitFiles: (root) => invoke<string[]>("git_files", { root }),
  gitTree: (root, statusSince, filesSince, all) =>
    invoke<TreeRead>("git_tree", { root, statusSince, filesSince, all }),
  gitGrep: (root, query, scope) =>
    invoke<GrepResult>("git_grep", { root, query, scope }),
  gitDiff: (root, file) => invoke<FileDiff>("git_diff", { root, file }),
  gitRangeStatus: (root, range) => invoke<ChangedFile[]>("git_range_status", { root, range }),
  gitRangeDiff: (root, range, file) => invoke<FileDiff>("git_range_diff", { root, range, file }),
  gitContent: (root, file) =>
    invoke<FileContent>("git_content", { root, file }),
  gitWatch: (root) => invoke("git_watch", { root }),

  async onGitChanged(handler) {
    return listen<string>("git_changed", (event) => handler(event.payload));
  },
  watchShown: (project, files) => invoke("watch_shown", { project, files }),
  async onShownChanged(handler) {
    return listen<string[]>("shown_changed", (event) =>
      handler(event.payload),
    );
  },
  fileRead: (root, file) => invoke<FileText>("file_read", { root, file }),
  fileWrite: (root, file, text, stamp, overwrite = false) =>
    invoke<FileWritten>("file_write", { root, file, text, stamp, overwrite }),
  pathRename: (root, from, to) => invoke<void>("path_rename", { root, from, to }),
  pathDelete: (root, path) => invoke<void>("path_delete", { root, path }),
  revealPath: (path) => revealItemInDir(path),
  copyText: (text) => writeText(text),
  async copyImage(rgba, width, height) {
    await writeImage(await Image.new(rgba, width, height));
  },
  setUnsaved: (unsaved) => invoke("leave_unsaved", { unsaved }),
  setRunning: (running) => invoke("leave_running", { running }),
  async onLeaveRequested(handler) {
    return listen<{ kind: "window" | "quit"; generation: number }>("leave_requested", (event) =>
      handler(event.payload),
    );
  },
  leaveHeard: (generation) => invoke("leave_heard", { generation }),
  leaveConfirmed: (kind) => invoke("leave_confirmed", { kind }),
  async onAppEnding(handler) {
    return listen("app_ending", () => handler());
  },
  async onMenuAction(handler) {
    return listen<string>("menu_action", (event) => handler(event.payload));
  },
  menuKeys: (table) => invoke("menu_keys", { table }),
  menuEnabled: (state) => invoke("menu_enabled", { state }),
  menuText: (state) => invoke("menu_text", { state }),

  remoteDirs: (host, path) => invoke<RemoteDirs>("remote_dirs", { host, path }),
  relayMachines: () => invoke<RelayMachines>("relay_machines"),
  relayLook: () => invoke<void>("relay_look"),
  relayOpen: (device) => invoke<{ host: string; version: string }>("relay_open", { device }),
  relayUpdate: (device) => invoke<{ updated?: string; current?: string; desktop?: true }>("relay_update", { device }),
  async onRelayChanged(handler) {
    return listen("relay_changed", () => handler());
  },
  hostingState: () => invoke<HostingState>("hosting_state"),
  hostingSet: (open) => invoke<void>("hosting_set", { open }),
  hostingKeepAwake: (on) => invoke<void>("hosting_keep_awake", { on }),
  hostingDisconnect: (device) => invoke<void>("hosting_disconnect", { device }),
  async onHostingChanged(handler) {
    return listen("hosting_changed", () => handler());
  },
  remoteDisconnect: (host) => invoke<void>("remote_disconnect", { host }),
  remoteRetry: (host) => invoke<void>("remote_retry", { host }),
  remoteStopSessions: (host) => invoke<void>("remote_stop_sessions", { host }),
  remoteRestart: (host) => invoke<void>("remote_restart", { host }),
  remoteRetire: (host) => invoke<boolean>("remote_retire", { host }),
  remoteDaemons: () => invoke<RemoteDaemon[]>("remote_daemons"),
  async onRemoteDaemon(handler) {
    return listen<RemoteDaemon>("remote_daemon", (event) => handler(event.payload));
  },
  remoteStates: () => invoke<RemoteState[]>("remote_states"),
  async onRemoteState(handler) {
    return listen<RemoteState>("remote_state", (event) => handler(event.payload));
  },
  async onIdleStopped(handler) {
    return listen<IdleStopped>("idle_stopped", (event) => handler(event.payload));
  },
  async onPtyTruncated(handler) {
    return listen<{ id: string }>("pty_truncated", (event) => handler(event.payload.id));
  },
  remoteRunning: (host) => invoke<RunningEntry[]>("remote_running", { host }),
  remoteClient: () => invoke<By>("remote_client"),
  async onStarted(handler) {
    return listen<RunningEntry>("started", (event) => handler(event.payload));
  },
  async onClients(handler) {
    return listen<ClientsNews>("clients", (event) => handler(event.payload));
  },
};

/** What the app does when there is no core behind it: say so, do nothing. */
const detachedCore: Core = {
  async harnesses() {
    return [];
  },
  async detect(agent) {
    return { id: agent, path: null, caps: null, fromLoginShell: false };
  },
  async setupChecks() {
    return { checks: [], fromLoginShell: false };
  },
  async manifestHarnesses() {
    return [];
  },
  async manifestHarnessSet() {
    throw new Error("no core to turn the harness on with");
  },
  async manifestHarnessRemove() {
    throw new Error("no core to remove the harness with");
  },
  async manifestFolder() {
    throw new Error("no core to show the folder with");
  },
  async manifestCheck() {
    throw new Error("no core to check the manifest with");
  },
  async manifestWrite() {
    throw new Error("no core to write the manifest with");
  },
  async manifestUndo() {
    throw new Error("no core to take the manifest back with");
  },
  async welcomeContinue() {},
  async welcomeShow() {},
  async aboutOpen() {},
  async aboutInfo() {
    return { version: "", os: "", arch: "", commit: null, osVersion: null, run: "", updateRun: null };
  },
  async pickProject() {
    return null;
  },
  async pickFiles() {
    return [];
  },
  async pickSavePath() {
    return null;
  },
  async copyFile() {
    throw new Error("no core to copy it with");
  },
  async projectInfo(path) {
    return { path, name: path, repository: null, isGit: false };
  },
  async setWindowTitle() {},
  async openUrl() {},
  async windowControl() {},
  async openAppMenu() {},
  async controlsCentre() {},
  async emojiPalette() {},
  async cursorInWindow() {
    return null;
  },
  async onFullScreen() {
    return () => {};
  },
  async setBadge() {},
  async notify() {},
  async unnotify() {},
  async onNoticeClicked() {
    return () => {};
  },
  async onWindowFocus() {
    return () => {};
  },
  async chime() {},
  async spawn() {
    throw new Error("not connected to Chord's core");
  },
  async spawnShell() {
    throw new Error("not connected to Chord's core");
  },
  async ptyReattach() {
    throw new Error("not connected to Chord's core");
  },
  async integratedStart() {
    throw new Error("not connected to Chord's core");
  },
  async integratedTrust() {
    throw new Error("not connected to Chord's core");
  },
  async signIn() {
    throw new Error("not connected to Chord's core");
  },
  async signInCancel() {
    return false;
  },
  async integratedSend() {
    throw new Error("not connected to Chord's core");
  },
  async integratedInterrupt() {},
  async integratedSendNow(): Promise<IntegratedSentNow> {
    throw new Error("not connected to Chord's core");
  },
  async integratedWithdraw() {
    throw new Error("not connected to Chord's core");
  },
  async integratedRun() {
    throw new Error("not connected to Chord's core");
  },
  async integratedStopCommand() {},
  async integratedCompact() {},
  async integratedReview() {
    throw new Error("not connected to Chord's core");
  },
  async integratedSignIn() {
    throw new Error("not connected to Chord's core");
  },
  async integratedAnswer() {},
  async integratedReply() {},
  async integratedConfigure() {
    return { model: null, mode: null, effort: null };
  },
  async integratedSnapshot() {
    throw new Error("not connected to Chord's core");
  },
  async integratedHistory() {
    return null;
  },
  async historyImages() {
    throw new Error("not connected to Chord's core");
  },
  async installedAgents() {
    return [];
  },
  async harnessModels() {
    throw new Error("not connected to Chord's core");
  },
  async harnessProfiles() {
    return [];
  },
  async accountsHere(_agent, _project, accounts) {
    return Object.keys(accounts);
  },
  async accountLimits() {
    return null;
  },
  async refreshLimits() {
    return null;
  },
  async integratedRewindPoints() {
    return { points: [], why: null };
  },
  async integratedRewindPreview(): Promise<IntegratedPreview> {
    throw new Error("not connected to Chord's core");
  },
  async integratedRewind(): Promise<IntegratedWentBack> {
    throw new Error("not connected to Chord's core");
  },
  async integratedRewindUndo(): Promise<IntegratedWentBack> {
    throw new Error("not connected to Chord's core");
  },
  async integratedHeld() {
    return false;
  },
  async integratedStop() {},
  async onIntegratedEvent() {
    return () => {};
  },
  async write() {},
  async resize() {
    return null;
  },
  async onPtySized() {
    return () => {};
  },
  async kill() {},
  async ptyProcesses() {
    return [];
  },
  async stopProcess() {},
  async pluginSources() {
    return [];
  },
  async pluginAdd() {
    throw new Error("no core");
  },
  async pluginFetch() {
    throw new Error("no core");
  },
  async pluginRemove() {},
  async pluginCheck() {
    return null;
  },
  async pluginUpdate() {
    throw new Error("no core");
  },
  async pluginEnable() {
    throw new Error("no core");
  },
  async pluginProjects() {},
  async onPluginState() {
    return () => {};
  },
  async onPluginSection() {
    return () => {};
  },
  async onPluginNotice() {
    return () => {};
  },
  async onPluginNotify() {
    return () => {};
  },
  async onPluginMark() {
    return () => {};
  },
  async onPluginOpenUrl() {
    return () => {};
  },
  async onPluginHears() {
    return () => {};
  },
  async pluginAction() {
    throw new Error("no core");
  },
  async onPluginPalette() {
    return () => {};
  },
  async pluginPalettePick() {
    throw new Error("no core");
  },
  async onPluginView() {
    return () => {};
  },
  async onPluginViewData() {
    return () => {};
  },
  async pluginViewMessage() {
    throw new Error("no core");
  },
  async onPluginStart() {
    return () => {};
  },
  async onPluginSend() {
    return () => {};
  },
  async pluginSent() {},
  async onPluginTell() {
    return () => {};
  },
  async pluginTold() {},
  async onPluginHeard() {
    return () => {};
  },
  async pluginSessionsTold() {
    return [];
  },
  async pluginStartSettled() {},
  async ptyCwd() {
    return null;
  },
  async onSessionEnded() {
    return () => {};
  },
  async onSessionIdentified() {
    return () => {};
  },
  async onSessionEvent() {
    return () => {};
  },
  async onShowRequest() {
    return () => {};
  },
  async onPresentRequest() {
    return () => {};
  },
  async notesKept() {
    return { standing: 0, brief: false, open: 0, page: null };
  },
  async notesBriefing() {
    return null;
  },
  async notesForget() {},
  async runEnd() {
    return false;
  },
  async teamsInUse() {
    return [];
  },
  async teamCheck() {
    return [];
  },
  async runState() {
    return null;
  },
  async runWaive() {
    throw new Error("not connected to Chord's core");
  },
  async runAllowRound() {
    throw new Error("not connected to Chord's core");
  },
  async onRunChanged() {
    return () => {};
  },
  async usageLog() {},
  async goingOn() {
    return { context: null, idle: null, goesOn: false, briefing: null, missing: false };
  },
  async readMedia() {
    throw new Error("no core");
  },
  async keepMedia() {
    throw new Error("no core");
  },
  async forgetMedia() {},
  async mediaGone(files) {
    return files.map(() => false);
  },
  async readDocumentImage() {
    throw new Error("no core");
  },
  async fetchWebImage() {
    throw new Error("no core");
  },
  async fileInfo() {
    throw new Error("no core");
  },
  async pageFilesBase() {
    throw new Error("no core");
  },
  async checkPageFile() {
    throw new Error("no core");
  },
  async pageFrame() {
    throw new Error("no core");
  },
  async pageAnyhow() {
    throw new Error("no core");
  },
  async pageFilesAnyhow() {
    throw new Error("no core");
  },
  async forgetPageFrame() {},
  async forgetPageFiles() {},
  async onDiffRequest() {
    return () => {};
  },
  async setSelection() {},
  async onTerminalRequest() {
    return () => {};
  },
  async onNotifyRequest() {
    return () => {};
  },
  async onNameRequest() {
    return () => {};
  },
  async onConductRequest() {
    return () => {};
  },
  async onConductCancel() {
    return () => {};
  },
  async conductAnswer() {},
  async conductAsking() {},
  async onConductAsking() {
    return () => {};
  },
  async onBrowserRequest() {
    return () => {};
  },
  async browserAnswer() {},
  async onSettingsRequest() {
    return () => {};
  },
  async settingsAnswer() {},
  async onSecretRequest() {
    return () => {};
  },
  async onSecretCancel() {
    return () => {};
  },
  async onSecretsChanged() {
    return () => {};
  },
  async secretGive() {
    throw new Error("no core");
  },
  async secretForget() {},
  async secretNames() {
    return {};
  },
  async secretSwap(_cwd, _session, text) {
    return { text, names: [] };
  },
  async worktreeAdd() {
    throw new Error("no core");
  },
  async takeWork() {
    throw new Error("no core");
  },
  async orchestratorDir() {
    throw new Error("no core");
  },
  // With no core there is no folder, and nothing wrong to say of it.
  async chatsDir() {
    return { dir: "", foreign: [] };
  },
  async worktrees() {
    return [];
  },
  async worktreeRemove() {
    throw new Error("no core");
  },
  async onFileDrag() {
    return () => {};
  },
  async onOpenSettings() {
    return () => {};
  },
  async settingsGet() {
    throw new Error("no core");
  },
  async settingsSet() {
    throw new Error("no core");
  },
  async settingsHandOver() {
    throw new Error("no core");
  },
  async onSettingsChanged() {
    return () => {};
  },
  async sessionStoreGet() {
    throw new Error("no core");
  },
  async sessionStoreHandOver() {
    throw new Error("no core");
  },
  async sessionStoreUpdate() {
    throw new Error("no core");
  },
  async onSessionStoreChanged() {
    return () => {};
  },
  async goalSet() {
    throw new Error("no core");
  },
  async goalClear() {
    throw new Error("no core");
  },
  async goalPause() {
    throw new Error("no core");
  },
  async goalResume() {
    throw new Error("no core");
  },
  async goalBudget() {
    throw new Error("no core");
  },
  async onGoalChanged() {
    return () => {};
  },
  async onGoalCleared() {
    return () => {};
  },
  async stylesGet() {
    throw new Error("no core");
  },
  async stylesSet() {
    throw new Error("no core");
  },
  async onStylesChanged() {
    return () => {};
  },
  async accountOverview() {
    return SIGNED_OUT;
  },
  async accountSignIn() {
    throw new Error("no core to sign in with");
  },
  async accountSignInCancel() {},
  async accountSignOut() {
    return { outcome: "signedOut", removed: false, revoked: false };
  },
  async accountSignOutEverywhere() {
    throw new Error("no core");
  },
  async accountDelete() {
    throw new Error("no core");
  },
  async accountExport() {
    throw new Error("no core");
  },
  async accountExportCancel() {},
  async onAccountExportProgress() {
    return () => {};
  },
  async accountMachines() {
    return [];
  },
  async accountMachineRemove() {
    throw new Error("no core");
  },
  async accountMachineRename() {
    throw new Error("no core");
  },
  async accountSwitch() {
    throw new Error("no core");
  },
  async accountSessionsHere() {},
  async accountSessionsGone() {},
  async sessionsHeldRead() {},
  async onSessionsHeldRead() {
    return () => {};
  },
  async onSessionsHeld() {
    return () => {};
  },
  async accountElsewhereBriefing() {
    throw new Error("no core");
  },
  async accountContinueChecks() {
    throw new Error("no core");
  },
  async accountContinue() {
    throw new Error("no core");
  },
  async accountContinueCancel() {},
  async onAccountContinueProgress() {
    return () => {};
  },
  async accountContinueClaim() {
    throw new Error("no core");
  },
  async accountContinueUndo() {
    throw new Error("no core");
  },
  async accountContinueForget() {
    throw new Error("no core");
  },
  async accountTakeNewerWork() {
    throw new Error("no core");
  },
  async accountContinueWaiting() {
    return [];
  },
  async accountProjectSync() {
    throw new Error("no core");
  },
  async accountProjectNever() {
    throw new Error("no core");
  },
  async accountStorage() {
    throw new Error("no core");
  },
  async accountStorageRetention() {
    throw new Error("no core");
  },
  async accountStorageEvict() {
    throw new Error("no core");
  },
  async accountChoose() {
    throw new Error("no core");
  },
  async accountApprove() {
    throw new Error("no core");
  },
  async accountDecline() {
    throw new Error("no core");
  },
  async accountReopen() {
    throw new Error("no core");
  },
  async accountMetDismiss() {
    throw new Error("no core");
  },
  async accountKeptRemove() {
    throw new Error("no core");
  },
  async accountKeptWriteBack() {
    throw new Error("no core");
  },
  async accountKeyShow() {
    throw new Error("no core");
  },
  async accountKeyFirstShow() {
    throw new Error("no core");
  },
  async accountKeySave() {
    throw new Error("no core");
  },
  async accountKeyCopy() {
    throw new Error("no core");
  },
  async accountKeyCopyEnd() {},
  async onAccountKeySaid() {
    return () => {};
  },
  async accountKeyKept() {
    throw new Error("no core");
  },
  async accountJoinKey() {
    throw new Error("no core");
  },
  async accountPairStart() {
    throw new Error("no core");
  },
  async accountPairCancel() {
    return SIGNED_OUT;
  },
  async accountReset() {
    throw new Error("no core");
  },
  async accountRequestApprove() {
    throw new Error("no core");
  },
  async accountRequestNotMe() {
    throw new Error("no core");
  },
  async accountAnswerDismiss() {
    return SIGNED_OUT;
  },
  async accountPhoneStart() {
    throw new Error("no core");
  },
  async accountPhoneCancel() {
    return SIGNED_OUT;
  },
  async accountPhoneAdd() {
    throw new Error("no core");
  },
  async accountPhoneNotMe() {
    throw new Error("no core");
  },
  async accountNewKeyPlan() {
    throw new Error("no core");
  },
  async accountNewKeyMake() {
    throw new Error("no core");
  },
  async onAccountChanged() {
    return () => {};
  },
  async takeOpened() {
    return [];
  },
  async onOpenRequested() {
    return () => {};
  },
  async browserOpen() {
    throw new Error("no core");
  },
  async browserFocus() {
    return { revision: 0, tabs: [], owner: null, active: null };
  },
  async browserCloseOwner() {
    return { revision: 0, tabs: [], owner: null, active: null };
  },
  async browserClose() {
    throw new Error("no core");
  },
  async browserActivate() {
    throw new Error("no core");
  },
  async browserNavigate() {
    throw new Error("no core");
  },
  async browserBack() {
    throw new Error("no core");
  },
  async browserForward() {
    throw new Error("no core");
  },
  async browserReload() {
    throw new Error("no core");
  },
  async browserHome() {
    throw new Error("no core");
  },
  async browserPlace() {},
  async browserHide() {},
  async browserTabs() {
    return { revision: 0, tabs: [], owner: null, active: null };
  },
  async onBrowserTabs() {
    return () => {};
  },
  async browserKeys() {},
  async onBrowserFocused() {
    return () => {};
  },
  async browserSnapshot() {
    throw new Error("no core");
  },
  async browserClick() {
    throw new Error("no core");
  },
  async browserType() {
    throw new Error("no core");
  },
  async browserConsole() {
    return [];
  },
  async browserScreenshot() {
    throw new Error("no core");
  },
  async browserEval() {
    throw new Error("no core");
  },
  async transcripts() {
    return [];
  },
  async transcriptsMany(projects) {
    return projects.map(() => []);
  },
  async sessionTitle() {
    return null;
  },
  async hookStatus(project) {
    return { installed: false, settings: project, events: "" };
  },
  async hookStatusMany(projects) {
    return projects.map((project) => ({
      installed: false,
      settings: project,
      events: "",
    }));
  },
  async hookInstall(project) {
    return { installed: false, settings: project, events: "" };
  },
  async hookUninstall(project) {
    return { installed: false, settings: project, events: "" };
  },
  async gitStatus() {
    return [];
  },
  async gitReviewTargets() {
    return { branch: null, defaultBranch: null, branches: [], commits: [] };
  },
  async gitFiles() {
    return [];
  },
  async gitGrep() {
    return { hits: [], truncated: false };
  },
  async gitDiff() {
    return { lines: [], binary: false, truncated: false };
  },
  async gitRangeStatus() {
    return [];
  },
  async gitRangeDiff() {
    return { lines: [], binary: false, truncated: false };
  },
  async gitContent() {
    return { lines: [], binary: false, truncated: false };
  },
  async gitWatch() {},
  async onGitChanged() {
    return () => {};
  },
  async watchShown() {},
  async onShownChanged() {
    return () => {};
  },
  async fileRead() {
    throw new Error("no core to read the file with");
  },
  async fileWrite() {
    throw new Error("no core to write the file with");
  },
  async pathRename() {
    throw new Error("no core to rename it with");
  },
  async pathDelete() {
    throw new Error("no core to delete it with");
  },
  async revealPath() {},
  async copyText() {},
  async copyImage() {},
  async setUnsaved() {},
  async setRunning() {},
  async onLeaveRequested() {
    return () => {};
  },
  async leaveHeard() {},
  async leaveConfirmed() {},
  async onAppEnding() {
    return () => {};
  },
  async onMenuAction() {
    return () => {};
  },
  async menuKeys() {},
  async menuEnabled() {},
  async menuText() {},
  async remoteDirs() {
    throw new Error("no core to reach a machine with");
  },
  async relayMachines() {
    return { relay: { state: "signed_out" }, machines: [] };
  },
  async relayLook() {},
  async relayOpen() {
    throw new Error("no core to reach a machine with");
  },
  async relayUpdate() {
    throw new Error("no core to reach a machine with");
  },
  async onRelayChanged() {
    return () => {};
  },
  async hostingState() {
    return { open: false, keepAwake: false, heldAwake: false, attached: [] };
  },
  async hostingSet() {
    throw new Error("no core to host with");
  },
  async hostingKeepAwake() {},
  async hostingDisconnect() {},
  async onHostingChanged() {
    return () => {};
  },
  async remoteDisconnect() {},
  async remoteRetry() {},
  async remoteStopSessions() {},
  async remoteRestart() {},
  async remoteRetire() {
    return false;
  },
  async remoteDaemons() {
    return [];
  },
  async onRemoteDaemon() {
    return () => {};
  },
  async remoteStates() {
    return [];
  },
  async onRemoteState() {
    return () => {};
  },
  async onIdleStopped() {
    return () => {};
  },
  async onPtyTruncated() {
    return () => {};
  },
  async remoteRunning() {
    return [];
  },
  async remoteClient() {
    return { client: "", label: "" };
  },
  async onStarted() {
    return () => {};
  },
  async onClients() {
    return () => {};
  },
};

declare global {
  interface Window {
    __TAURI_INTERNALS__?: unknown;
    /** Set by the end-to-end tests before the app loads. */
    __CHORD_CORE__?: Core;
  }
}

export function core(): Core {
  if (typeof window === "undefined") return detachedCore;
  if (window.__CHORD_CORE__) return window.__CHORD_CORE__;
  if (window.__TAURI_INTERNALS__) return tauriCore;
  return detachedCore;
}
