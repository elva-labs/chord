# Harnesses

A harness is the program a coding agent runs in: a full-screen TUI that
Chord runs in a pty, and that can often also run as a [session in
Chord](integrated.md), driven in messages with the conversation drawn by
the window. Everything above the harnesses sees a session with a harness
id, a project, and an id to resume by. An agent, in Chord, is a role a
session takes on rather than the program it runs in; the
[settings](reference/settings.md#agents) keep them.

Every harness keeps one contract with the core. Three are built in:
Claude Code, Codex CLI and Antigravity CLI, each with code of its own. More
can be added without a build of Chord, each from a manifest file that
describes it in plain data and leans on parts Chord already has;
[adding a harness by manifest](manifests.md) is the page for writing one,
and [Grok Build](grok.md) is given as one.

This page describes the contract: what a harness provides, and how the
core and the window use it. It then says what a manifest can give a
harness and what stays code, how a built-in harness is added, and what
the three built-in harnesses do within the contract.

## The contract

A harness is one type that implements the `Harness` trait. The trait asks
for four things and gives every other method a default:

- `describe`, the harness's [description](#the-description), plain data;
- `detect`, which finds its binary on the login shell's PATH;
- `launch`, which builds the command that starts a fresh terminal session;
- `resume`, which builds the command that resumes one by id.

Everything else a harness offers is an optional part: a second trait the
harness hands out when it has the part and answers with nothing when it
has not. The window never asks whether a part exists. It reads the
matching [capability](#what-a-harness-can-do) in the description, and the
[conformance checks](#how-the-contract-is-held) hold the two to each other.

| Part | What it does | Capability that says it | Without it |
| --- | --- | --- | --- |
| Conversation protocol | Starts and speaks to the harness as a session in Chord | `integrated` | The harness runs in a terminal only. |
| [Records](#past-sessions-and-history) | Reads the harness's own record of its sessions | none; the capabilities that need records say it | No past sessions, no titles from records, no history. A conversation is taken up whole, is never held at a point and cannot go back. |
| [Models](#models-efforts-and-profiles) | Lists its models at run time | `listsModels` | Only the models its description names are offered. |
| [Profiles](#models-efforts-and-profiles) | Lists the named profiles of its configuration | `hasProfiles` | A new session is not asked which profile. |
| Installed agents | Reads the agents installed for the harness | none | None are listed for it. |
| [Installer](#hooks-and-the-tool-server) | Installs Chord's hooks and tool server into its configuration | `heard` | Its turns in a terminal are not heard to end, so no session starts it and no workflow names it. |
| [Limits](#limits-and-what-a-start-gives-one-harness) | Reads an account's usage limits | none | No limits are read or kept for it. |
| [Carry](#carrying-a-conversation) | Takes a conversation out and places it on another machine | `carries` | Its conversations cannot continue on another machine. |
| [Judge](reference/sessions.md#chords-judge) | Answers Chord's goal judge in one run, given no tool, on the first small model its description's `judge_models` names that the account has | none | It is not chosen to judge a goal. |

A built-in harness that can review commands identifies the login that
would receive the request. Chord keeps a digest to check that the login
still has [permission for Automatic](reference/settings.md#choosing-a-reviewer).
Codex identifies the workspace, member and inherited API destination.
Worktree trust entries leave consent unchanged. Claude Code includes
provider destinations, credential overrides and login helpers. Session
markers and display preferences leave consent unchanged. OpenCode uses provider
configuration and credentials so updating the program preserves consent.
A harness that can confirm only that someone is signed in remains
available for a pin.

A conversation protocol gives the harness's name as the window is told it,
the process to start with its arguments, environment and directory, and a
fresh driver that reads and writes the harness's lines for one session. It
also says whether the harness holds a folder as trusted, and records that the
user trusts one, in the way the harness's own question would; these two have
no defaults, and are not what `trust_start` does for a terminal start. A
protocol may also give the mode a conversation resumed with none named starts
in, and say whether trust in one folder reaches another. The protocol
names the [folder to trust](integrated.md#trust) for the card and checks
that the answer still applies when it records it. Where the harness
reaches Chord's tool server only through its own configuration, so that a
start cannot give it the server, the protocol says why a session that
follows a workflow is not started where the configuration does not name it.
Where the harness does not keep a team run's holds as a conversation, it
says why a session of it is not started in a run. Left at their defaults,
these starts are allowed. [Sessions in Chord](integrated.md) describes the
conversation itself.

Four more methods let a harness take part in a start. `start` makes what a
start gives this harness alone, `terminal_start` adds to it once a terminal
session's tool server is known, `trust_start` takes a folder's trust into
it, and `watch_terminal` follows a terminal session from the core. A harness
with nothing to give leaves each at its default, and its session starts on
what every harness shares. `names_server_vars` says whether the harness
passes its tool server only the variables the server's entry names. Of the
others, `version` has a default that asks the binary within the setup
check's deadline, `signed_in` answers that the harness's credentials are not
known unless it says, and `describe_at` gives the description as it stands
under a home, which only the modes may differ in.

### The registry

The core owns a shared registry of immutable snapshots, which holds the harnesses
in the order they are offered: Claude Code, Codex, then Antigravity CLI,
then each manifest harness turned on on that machine, in the order of its
file's name. It refuses a second harness with the id of one it holds, so a
manifest cannot take a built-in harness's id. Everything that needs the
harnesses asks it: the descriptions, the ids a workflow or the start tool
may name, the harnesses whose turns Chord hears, the ones that can run as a
session in Chord, and the adapter for an id. Nothing outside a harness's
own code picks one by its name. The app and a remote machine's core run the
same version, so the list a window gets is that machine's, its manifests
included. An approved manifest becomes available at once. A change to a harness in use keeps its old entry until its sessions end; a change to an idle harness applies at once. Each approved file updates independently. A file that does not read keeps its loaded entry and does not block changes to another file. External file changes, including account sync, wait until the core next starts unless the owner approves them through Chord.

### Detection

Each harness is looked for once, on the login shell's PATH. A machine with one
of them shows no sign of the others, and a new session starts it. With
more than one, a new session opens the choice in place under the project's
name, a row per harness, and the
list of earlier sessions to resume says whose each one is; the session
rows themselves carry no harness tag. The cursor starts on
the harness last started in the project, marked `last used`, else the first
installed; Up and Down move it, Enter or a click starts that harness, alone
whatever workflow the project follows, Escape closes the choice.

### The description

A description is plain data that the core sends to the window whole, and
the window decides by it and never by a harness's id. It holds:

- the harness's id, its name as a product and its short name;
- its binary, the variable that names its configuration directory and that
  directory's default under the home; an empty variable means none moves
  it, and no account names a directory for the harness;
- how it is set up: the install command for the platform where there is
  one, the link to its guide, and the oldest version Chord's conversations
  need;
- how it signs in: the command a user runs in a terminal, the arguments that
  sign in through the browser and the ones that tell whether it is signed
  in, whether sign-ins for different accounts may overlap, and the words the
  window shows when a usage read fails for want of a sign-in or an account
  has no plan limits. Words may name `{product}` and `{binary}`. What a
  description leaves out is filled in, as the setup command from the
  binary;
- how far trust in a folder reaches, when the harness says so;
- its [capabilities](#what-a-harness-can-do);
- its models, in menu order with their capability tiers, its fixed effort
  choices from least to most, whether a conversation's model list includes
  every model's efforts, and the prefix a reported model name carries before
  the model family;
- the words the window uses of its profiles: what one is called, the file it
  is kept in with `{name}` for the profile's name, and the file a session
  with no profile runs on;
- whether the start tool's `agent` argument, which otherwise names a role,
  takes the harness's id for the harness;
- the words the window shows under a goal the harness checks itself, such
  as "{product} checks at each stop", with `{product}` for its name; empty
  for a harness that runs no goals of its own;
- its permission modes.

The harnesses a workflow or an agent may name, the start and settings
tools' choices and the setup checks are built from these descriptions, and
in the window so are the order harnesses are offered in and the names they
go by. The window asks the core for them before it draws anything.

### Permission modes

An added harness can also advertise a separate catalogue of
[Chord permission modes](integrated.md#chord-permission-modes) for
conversations. Its ids never go to the agent.

A description also lists the harness's permission modes, in the order its
menus offer them. Each has its id, its name, a line on what it allows where
the harness gives one, and where it stands on one scale every harness
shares, from 0 for a mode that cannot edit, through 1 for one that asks
before anything changes, to 5 for one that asks nothing. It says whether
Chord starts a session in the mode and lets a session switch to it, whether
a new session begins in it when it was the user's last choice, and which
mode a session begins in when nothing else is said. A mode that is kept as
another, as Codex's Auto review is kept as Auto with Codex's reviewer
beside it, says so, and the settings file holds it that way. When one
session starts another on a different harness, the new one begins in the
widest mode that goes no further on the scale, as [the orchestrator
doc](orchestrator.md) describes. A harness's own details of a mode, such
as Codex's approval policy and sandbox, stay with the code that drives it,
which has one entry for each mode described.

| Claude Code        | Standing | Codex       | Standing | Antigravity CLI | Standing |
| ------------------ | -------- | ----------- | -------- | --------------- | -------- |
| Plan               | 0        |             |          | Plan            | 0        |
| Default, Don't ask | 1        | Read only   | 1        | Default         | 1        |
| Accept edits       | 2        |             |          | Accept edits    | 2        |
|                    |          | Auto        | 3        |                 |          |
| Auto               | 4        | Auto review | 4        | Auto            | 4        |
| Bypass permissions | 5        | Full access | 5        |                 |          |

## What a harness can do

A description says what the harness can do as a set of capabilities, each
what the harness's own code in the core knows to be true of it. The window
decides by these, never by a harness's id, how it treats a session. Each
capability, with what the window does with it and what each built-in
harness says; a manifest harness's are derived from its file, as
[what the harness can do](manifests.md#what-the-harness-can-do) lists:

| Capability | What it means | What the window does with it | Claude Code | Codex | Antigravity CLI |
| --- | --- | --- | --- | --- | --- |
| `resumable` | Its sessions can be reopened by id. | Nothing; no part of the window or the core reads it. | yes | yes | yes |
| `titles` | Its sessions carry a human-readable title. | Nothing; no part of the window or the core reads it. | yes | yes | yes |
| `integrated` | It can run as a session in Chord, in messages. | Offers it as a session in Chord. | yes | yes | yes |
| `acp` | It speaks the Agent Client Protocol. | Nothing; the core's driver for it follows the protocol. | no | no | yes |
| `heard` | Chord installs what lets it hear a terminal session's turns end and lets the session reach Chord's tools. | Lets another session start it and a workflow name it, since the starter waits on its turns and is answered through those tools; says why where it cannot. | yes | yes | yes, not on Windows |
| `mintsOwnId` | It mints a new session's id itself. | Takes a terminal session's tool calls at its token's word until the id is learned, and carries what was started from its folder over to it once it is. The core asks no id of it. | no | yes | yes |
| `turnSource` | Where a terminal session's turns are heard from: the hooks, or a log of its own the core reads. | With the hooks, a session at rest is idle only once they are heard, its output marks activity, and quitting one whose hooks are not heard may stay. With a log, output counts only after a permission request, and a turn the log said was cut stays cut. | hooks | log | hooks |
| `reportsMode` | Its hooks say a terminal session's mode. | Holds a start from the terminal to the mode the hooks last said, rather than the one the session started in. | yes | no | no |
| `goesBack` | A conversation can go back to before a message of the user's. | Offers going back, and treats a conversation that cannot as one nothing can go back in. | yes | yes | no |
| `filesBack` | Going back can put files back. | Offers putting files back and shows what would change, or says the files stay and going back cannot be undone. | yes | no | no |
| `forks` | A conversation at rest can be forked from its end into a new session. | Offers Fork in a session's menu and the palette for a session in Chord, and greyed with `forkCommand` for one in a terminal. | yes | yes | yes |
| `forksAtMessage` | A conversation can also be forked from before a message of the user's. | Offers Fork from here on a message and a new session among the ways to go back. | yes | yes | no |
| `forkCommand` | What the user types in a terminal session to fork it there. Empty where it has none. | Says it under Fork, greyed, for a terminal session. | `/branch` | `/fork` | `/fork` |
| `restartsOnGoingBack` | A conversation goes back, and goes on after a limit, by starting its run again, and is held at the point until it does. | Asks whether a conversation is held, says the run is starting again, and starts a run at rest again for a new compaction figure or after a limit. | yes | no | no |
| `goesOnAfterLimit` | A conversation a usage limit cut short can go on by itself. | Offers going on by itself once the limit resets, where the harness can restart at rest or go on from notes. | yes | yes | no |
| `resumesAcrossAccounts` | Another login can resume its placed conversation whole. | A switch of login makes the conversation cold. An agent without this capability starts from notes even for a short conversation when notes are on. | yes | yes | no |
| `goesOnFromNotes` | Its records judge whether a conversation that rested cold and large goes on from its notes. | Asks, before the next message, whether the conversation goes on from its notes in a fresh one; one whose records cannot judge is always taken up whole. | yes | yes | yes |
| `compactsWhenAsked` | Chord can ask a conversation to compact, with what the summary should keep. | Sends the compact command as that request. Another harness's compact command goes to it as the command it lists. | yes | yes | yes |
| `compactsAtFigure` | A run compacts at the context figure Chord gives it and keeps its cache for as long as Chord says. | Gives it the figure and the cache lifetime, and tells a conversation to wrap up its turn at the figure where going on from notes is on. | yes | no | no |
| `coldAfterMinutes`, `startedColdAfterMinutes` | The minutes at rest after which a conversation's prompt cache is taken to have lapsed, and the same for a conversation another session started. Empty where it is never taken to have. | Judges a conversation cold by them. | 58 and 4 | 58, none | none, none |
| `messageClosesQuestions` | A message sent while a conversation waits on a question of its own settles the question and is read in that turn. | Sends the message as the answer. | yes | yes | no |
| `commands` | A conversation takes slash commands, listed once ready. | Offers them in the composer and sends one as a command. | yes | yes | yes |
| `offersStepTools` | The harness accepts an explicit request for step tools. | Shows [Let Claude Code list its steps](reference/settings.md#let-claude-code-list-its-steps). | yes | no | no |
| `reviews` | Can review a Git target or custom instructions. | Offers [Review…](reference/sessions.md#reviewing-code-with-codex) in the composer and a target picker for `/review`. | no | yes | no |
| `hasProfiles` | A session can run under a named profile of its configuration. | Asks which profile when a session starts, and hands a starter's profile to a session it starts on the same harness and account. | no | yes | no |
| `listsModels` | It lists its models at run time, under names of its own. | Reads its list and shows its models by the list's names. | no | yes | yes |
| `defaultModelOnly` | The one model Chord names for it is `default`, its own configured one. | Starts a session on `default` with no model, and names on a row the model the harness says it runs on. | no | yes | no |
| `terminalEffort` | Its terminal takes a reasoning effort on its command line. | Lets an effort chosen for a session reach a terminal start and resume. | no | no | yes |
| `knowsSubagents` | Its conversations say what their subagents do. | Lists a conversation's subagents under its row. | yes | yes | no |
| `subagentThreads` | Its subagents are conversations of their own, each read from its records as any of its conversations is, under the id its task carries. | Opens a subagent's row as its own conversation, read only over its session's, where another harness's row opens its session at the call that started it. | no | yes | no |
| `titleFromTerminal` | It names a terminal session in the terminal's title. | Names the row from the terminal's title, and takes a title in its records as one the user gave. | yes | no | no |
| `turnModels` | Its record of a conversation names each turn's model. | Shows each turn under its model rather than the harness's name. | yes | no | yes |
| `sendNow` | What sending waiting messages now does: interrupts the turn or steers it. | Says so on the button that sends them. | interrupts | steers | steers |
| `turnUsage` | Its records give a terminal turn's tokens and context. | Asks the core to read them into the usage log at each turn's end. | yes | yes | no |
| `forgetsInstructions` | Resumed afresh, it lets go of the instructions it was first given. | Tells the user where a resumed session keeps the instructions of its start. | yes | no | no |
| `keepsSubagentTools` | Resumed, it keeps its own subagent tools as its session started with them, since the settings that take them away are given as it starts. | Says so beside the instructions a resumed session keeps. | no | yes | no |
| `drawsTurnBullets` | Its terminal draws a bullet before each thing a turn says or does. | Tells a turn's output from housekeeping by it. | yes | no | no |
| `quitPresses` | How many times its terminal is pressed Ctrl+C to quit it, for one that writes down state as it shuts down. 0 for one that is hung up on at once. | Quits a terminal session so. | 5 | 0 | 0 |
| `asksBeforeStart` | Its terminal asks the user itself before another session is started, in each mode but full access. | Compares no mode of such a terminal before a start, and takes the mode it was started in for its mode. | no | yes | no |
| `carries` | Its conversations can be taken out and placed on another machine to continue there. | Nothing in the window reads it; the conformance checks hold it to the carry part. | yes | yes | yes |
| `goals` | Who runs a session's goal: `native`, the harness's own goals, `chord`, Chord's judge, or none where its sessions take no goal. It is the harness's default; its own engine can send one session's goal to Chord's judge, as for a Claude Code session whose hooks are off, and the goal kept names the engine that actually runs it. A `/goal` typed in Antigravity CLI's own terminal is `agy`'s and not a goal Chord keeps. | Offers a goal for its sessions, and names the goal's checker from the engine the goal keeps, never from this. | native | native | chord |
| `goalBudget` | A goal can be given a budget of tokens, which the harness keeps. Only a harness that runs goals natively has one. | Asks for a budget with a goal. | no | yes | no |

A harness a manifest describes, such as [Grok Build](grok.md), has the
capabilities its manifest fills in and none of the others. A manifest says
nothing of forking, so `forks` and `forksAtMessage` are false and
`forkCommand` is empty for one.

A capability that names a part is true exactly when the harness has the
part, and one that needs a part is never true without it. The
[conformance checks](#how-the-contract-is-held) list them.

A harness's installed agents are read per harness in the core, each naming
the harness it was read for, and shown in groups by the place they were read
from that hide when empty, so no capability decides them.

A session whose harness the window has no description of is taken at the
safe side of each: no id of its own, turns from the hooks, nothing offered
that it might not have, no title claimed as the user's, sending now said to
interrupt, no mode known of its terminal, so a start from it is asked
about, and no goal or budget offered.

## Models, efforts and profiles

A description lists the model names a harness always takes, their labels
and their capability tiers, and its fixed effort choices from least to
most. Claude Code lists Fable, Opus, Sonnet and Haiku in that order. Codex
lists its own default, followed in pickers by the models its account lists
at run time. Antigravity CLI lists its models at run time, with each
model's efforts. The model reader is given the project, the captured
environment and the account directory. The profile reader is given the
harness's directory for the account.

A description says whether a conversation's model list includes every
model's efforts. Codex's does, so a separate read is unnecessary once a
session has listed them. Antigravity CLI's gives efforts for the current
model alone, so its reader is asked even after a conversation's list is
heard. The window keeps each list by harness, machine and account.

Presets use the first harness whose turns Chord hears and its described
tiers. With the built-in order, the workflow's orchestrator runs Fable,
work runs Sonnet and review runs Opus. A team model named `default` goes
to the start tool as no model when the harness says it uses its own
default.


## Past sessions and history

Each harness's adapter can give the core a reader of the harness's own
records, which answers the same questions for every harness: the past
sessions of a project, of several projects at once from one read, what the
harness calls a session now, and what a conversation said before, as the
events a session of it would have sent. It also says how a conversation is
taken up again (whole, missing, or from its notes where it is cold and
large; see [going on from notes](tokens.md#going-on-from-notes)), the point a conversation is held at after
going back, the messages a conversation can go back to before and how it
goes back, and the tokens of the last turn of a session in a terminal for
its usage log. Each harness checks these in its own order: Claude Code
finds the transcript first and judges the conversation as it stands at the
point it is held at, Codex asks its index whether the thread exists before
it reads the rollout, and Antigravity CLI looks for the conversation's
readable record by its id. The core asks them through the adapter and never
chooses a reader by the harness's name. Every call is
given the harness's directory under the account it names, resolved from the
harness's description as [accounts](#accounts) says, and the account's
directory as the window gave it, which a harness that finds its own home
reads its history and its points to go back to with. A call also gets the
captured environment and the points conversations are held at after going
back. A harness whose adapter gives no reader, or an id no adapter has,
lists no past sessions, has no titles from its records and no history, is
taken up whole, is never held, and cannot go back, rather than an error.
Only Claude Code holds a conversation at a point, and Claude Code and
Codex give their terminal turns to the usage log; a reader leaves out
what its harness does not keep.

The installed agents a session can be started as are read the same way, by
a reader of the harness's own agents that its adapter gives, harness by
harness in the order harnesses are offered: Claude Code's own and the
project's, then Codex's roles, then Antigravity CLI's. The call that asks
for them gives the account's directories by harness id; a harness the
account names none for reads its own. The reader also says which of them
run as themselves: the harness is started as such an agent, by the name the
reader gives, rather than told it. A start that asks for one is refused
unless the reader, read again for the session's folder, still gives it as
one that runs as itself. Only Antigravity CLI's own agents under its folder
in the home do.


## Hooks and the tool server

What Chord installs into a harness's own configuration is written the same
way, by an installer its adapter gives: the files in a project the harness
keeps its hooks in and their format, the events it is given hooks for, and
where it is pointed at Chord's tool server, per account or in the project.
The core asks every installer, in the order harnesses are offered, to add
its hooks to a project and its worktrees and to point its harness at the
server, to take both out again, and to forget the server of a worktree
that is gone. It asks each whether its part is in place for the status and
whether a terminal's turns are heard to end. An installer whose harness
runs a folder's hooks only once trusted has it trust the hooks Chord wrote,
wherever they are installed. The installer also copies the
trust its harness was given for a project to the project's worktrees, says
whether one of its files in the chats folder holds more than Chord wrote
there, names the files the move from Chord's earlier name edits and how,
and says which of its hooks' events is a prompt, a stop, a failed turn, a
permission request or a wait in the session log. It supplies the daemon
commands its hooks run and the project folders its harness reads
customizations from, including folders Chord writes nothing in, and the
instruction files its harness reads in the folder it runs in and in every
folder above it. The daemon dispatches those commands through the
registered installers, and the chats folder checks those folders and files
for anything that affects a conversation. Before the chats folder compares
one of an installer's files with what Chord writes, the installer takes out
what its harness writes there itself, such as the rules Claude Code keeps
when the user allows a tool at its own prompt. The
[hooks](hooks.md#what-is-installed) say what each writes. A
harness whose adapter gives no installer, or an id no adapter has, has
nothing installed for it: its turns in a terminal are not heard to end, a
session of it that needs the tool server has the server named on its
command line wherever there is one, nothing is removed, trusted or renamed
for it, and no event is read as its own in the session log.


## Limits and what a start gives one harness

An account's usage limits are read by a reader the harness's adapter gives,
which asks the harness as [reading the limits with no
session](integrated.md#reading-the-limits-with-no-session) describes for
each. It is handed the harness's directory under the account, resolved from
the harness's description as [accounts](#accounts) says, and the limits it
reads are held for that directory. A harness whose adapter gives no reader,
or an id no adapter has, has no limits read or held: a read for it fails
saying no limits are read for it, and the limits a session of it reports
are not kept.

What a start gives one harness alone, its adapter makes from what the core
knows of the start: the project, the account's directory, the captured
environment, the model, and what the window asked for the prompt cache,
compaction, wrapping up, the profile and a resumed session's instructions.
What it makes is the harness's own: the core keeps it for the harness's
launch and driver, and reads from it only where the session was started to
compact and whether the user's own figure wins, which the window is told.
The core writes nothing into it: where a folder is given its trust for one
session, the core asks the harness to take that trust into what it made,
and a harness that takes trust so, as Codex and Antigravity CLI do, says it
did. Claude Code is given the variables that spend fewer tokens and the
context it compacts at, both as its settings files under the account and in
the project allow, the context at which a conversation is told to wrap up
its turn unless the user's own compaction figure wins, and whether its
record of the first system prompt is turned off; in a terminal, also the
files of the session's own it reads a workflow's instructions and the tool
server from. Codex is given its profile's settings, read as [Codex
profiles](#codex-profiles) says, and in a terminal the tool server its own
configuration already names, which it is told again. They are made at the
point a start reads the profile, so a profile that cannot be read refuses
the start before the account's directory is made and before any file of the
session's own is written, and a terminal session's files are written once
its tool server is known. A harness whose adapter makes nothing of its own
is given nothing, and starts on what every harness shares.


## Carrying a conversation

A harness that carries conversations hands out a carry part. It builds an
opaque handle from a local conversation's id and its folder, reports the
harness's installed version, and says whether a conversation written by one
version can be placed on a machine running another: yes, yes with a warning,
or no with a reason. It takes a conversation out as the files that make it
up under the account's directory, each saying whether it grows by appending
or is replaced, with a consistent snapshot where a file is a live database.
It places a carried conversation in its own folders on another machine,
and undoes a placement that was not resumed. Once a carried conversation's
files have come and before anything changes, it says what placing it here
would cost beyond these promises: nothing, a loss the user is warned of
first, or a reason it cannot be placed.

The shared flow handles bounded reads, compression, encryption, retrying and
storage, and never chooses a file layout by the harness's name. A placement
keeps these promises:

- It validates the conversation's id, which is untrusted and reaches both
  paths and the resume command line, and accepts only the paths that taking
  that conversation out could have produced. It refuses the whole payload,
  before writing anything, on any other path or on two paths that differ only
  in case.
- It writes only inside the harness's folders for the target account, and
  follows no symbolic link below that root.
- It refuses a version that cannot read the conversation, writing nothing.
- It rewrites the path fields it knows from the origin's to the target's,
  and makes the harness able to find and resume the conversation, as by
  updating its index.
- It calls the receipt callback the shared flow gives it before it changes
  any harness file or index outside its own staging, so a crash or quit
  midway can be undone on the next start. It stages its writes, so an error
  leaves no partial file, and commits the primary file or index entry last.
- It handles a conversation already here explicitly. One that is older, as
  when a continued session comes back to its home machine, is extended or
  replaced in a way undoing can reverse. One that is identical places
  nothing, or for a harness whose files only grow is refused as an equal or
  newer copy being here. One that holds anything the carried copy lacks is
  refused and left untouched.
- It runs none of the harness's hooks or other side-effecting commands.

Undoing a placement that was not resumed also covers one a crash interrupted
after its receipt was kept. It removes the files and index rows the
placement made and restores any older files it replaced or extended. It
leaves every other conversation alone, and a conversation that has grown
since the placement, saying what it left. Undoing twice is safe. The shared
flow does not undo a conversation once it has resumed, and discards the
receipt then.

Claude Code exports its main JSONL transcript and the folder beside it for
the same conversation id, including subagents and tool results. Symbolic
links below the account root are refused. Codex exports the thread's newest
rollout and every rollout its history reaches, and never its databases,
since it rebuilds its index of a thread from the rollout. Antigravity CLI
requires the same resolved project path on both machines. See
[moving a session here](reference/sessions.md#moving-a-session-here)
for the checks before it accepts a conversation.

Codex keeps a thread in the rollout its index names and never moves that
entry to another file. A thread that comes back to a machine after a
message was taken back in it elsewhere arrives with a newer rollout than
the one the index here names; an index entry naming a rollout that is gone
while others of the thread are here is in the same state. Placing either
costs the copy here: Codex is asked to delete the thread, which removes its
rollouts, its index entry and everything Codex keeps of it beside them,
such as its name, pins and logs. The rollouts are written back as they
were, the conversation is placed over them, and Codex reads the thread
afresh from its newest rollout, after which it lists only the turns that
rollout holds. Every check of the placement runs before the delete, and the
delete happens only when the user went on past the warning that names this
cost; a placement that finds the cost the card did not show stops with
nothing changed. Undoing the placement does the same once its own files are
gone, so Codex resumes the copy that was here; what Codex kept beside the
rollouts stays lost. Codex refuses to delete a thread another thread forks
from, and the placement then stops with nothing changed.

## How the contract is held

Three kinds of check keep a harness to the contract. The conformance checks
and the core guards read the registry, so a built-in harness added to it is
held by them with no test written for it. The window guard names the built-in ids.

The conformance checks run every registered harness through the contract:

- Its description holds together. The id is lowercase words joined by
  dashes and no two harnesses share one, the words are not empty, the modes
  have unique ids, and exactly one is the mode a session begins in and is
  one that is started in and kept. No standing is past the scale, a kept
  mode edits and still asks somewhere, and a mode kept as another is kept as
  one that is kept. The models and efforts are unique and the tiers
  ascend. A harness that takes only its own default names no other model.
  A started conversation's cache never outlasts any other's. Under a home
  the description differs from the plain one in its modes alone.
- Its capabilities say the parts it has. `integrated` is whether it has a
  conversation protocol, `listsModels` whether it has models, `hasProfiles`
  whether it has profiles, `carries` whether it has carry, and `heard`
  needs an installer. `mintsOwnId` is the opposite of the harness taking
  an id. `reportsMode` needs `heard`; `acp`, `goesBack`,
  `goesOnAfterLimit`, `commands`, `compactsWhenAsked`,
  `messageClosesQuestions`, `knowsSubagents` and `subagentThreads` need a
  conversation;
  `goesOnFromNotes`, `turnModels` and `turnUsage` need records;
  `subagentThreads` needs `knowsSubagents` and records; `filesBack`
  needs `goesBack`; `restartsOnGoingBack` needs `goesBack` or
  `goesOnAfterLimit`; and `terminalEffort` needs an effort to give.
  `goals` is `native` exactly when it has goals of its own, and any goal
  needs a conversation; `goalBudget` needs goals of its own; and it judges
  goals exactly when its description names small models to judge on.
- Its start and its resume build a command, on Linux and macOS. The
  program is found by its binary on the PATH and run in the project, the
  session is named to Chord's tools, a resume names the session, a model
  goes on the command line, each mode gives a command of its own that
  differs from another mode that stands differently, and a mode the
  description does not offer is refused.
- Its conversation, where it has one, opens and ends a turn, started and
  resumed, against a stand-in on Linux and macOS: it comes up under the id
  it was given, ends its turn done, ends cleanly, is not held once it ended
  and tells of no error. Where it has goals, which Chord's judge may run,
  it is ready under its conversation's id, its turn's end says the
  session's activity, and the text the turn ended with is told whole,
  which is what the judge reads and what a goal line is sent after.

In the core, one test fails when a harness's id is written out as a string
in code compiled outside tests and outside that harness's modules. A second
fails when the count of paths into a harness's modules from each file
outside them differs from the count recorded for that file, so a removal
lowers the recorded count; a new harness's registration raises the one for
the file that holds the registry's list. A third fails when a source file is
not reached through the module tree, so no file escapes the other two.

In the window, a test fails when one of the built-in harnesses' ids is
written out in the window's scripts or markup. Its list of allowed places is
empty. The window gets harness ids, names, words, models, efforts, modes and
capabilities from the descriptions, and its tests run it against a harness
it has no built-in knowledge of.

## Built in or from a manifest

A built-in harness is code in the core that implements the contract
itself, part by part. A manifest harness is one implementation of the
contract that every manifest shares, filled in from the file:

| Part | What a manifest harness has |
| --- | --- |
| Description | The names, the program, its folder and variable, setup and sign-in, models, efforts and modes from the file. Its capabilities are derived from what the file fills in, and every other one is off. |
| Terminal | The program with the arguments its templates give, through the same pty launch as every harness. |
| Conversation protocol | The shared Agent Client Protocol driver, with the arguments, the environment and the modes the file gives. |
| Installer | Hooks written as Claude Code writes them, into the one file in each project the manifest names, with the events mapped by the names it gives. |
| Records | The agent's own `session/list` for past conversations and their titles, and `session/load` for what was said, each read starting the agent. |
| Model listing, profiles, installed agents, limits, carry, judge | None. |

So a manifest gets a working terminal and conversation, a choice of model,
effort and mode, turn ends heard where the harness's hooks are shaped as
Claude Code's, and past conversations where its agent lists them. What
stays code:

- a tool server given to a conversation, and approval of Chord's own tools;
- a harness's own trust of a folder, such as Codex's hook hashes or
  Antigravity CLI's trusted folders;
- records read from the harness's own files, going back, holding a
  conversation at a point, and judging whether one goes on from its notes;
- watching a terminal session for an id the harness mints;
- usage limits, profiles, installed agents and carrying a conversation;
- a compaction figure, goals of its own, and anything a start gives one
  harness alone.

[What a manifest cannot say](manifests.md#what-a-manifest-cannot-say) has
the full list, and [the keys](manifests.md#the-keys) what each one does.
The conformance checks run sample manifests through the contract, which
holds the implementation every manifest shares; a file of your own is held
by the loader's checks as it is read.

## Adding a built-in harness

1. Write the description: the names, the binary, the configuration
   directory, the setup and sign-in, the models and efforts, the profile
   words, the permission modes and the capabilities. Start the capabilities
   from the set that says the harness can do nothing and turn on each one
   that is true. Every mode has a standing on the scale the modes table
   above shows, and exactly one is the mode a session begins in.
2. Implement `Harness`: `describe`, `detect`, `launch` and `resume`. A start
   and a resume put the session's id, the model, the effort where the
   terminal takes one, the mode and the first prompt on the command line in
   the harness's own spelling, and refuse a mode the description does not
   offer. The session's token goes in the process's environment as
   `CHORD_SESSION`, with `CHORD_ROLE` for the session that follows a
   workflow and `CHORD_WAKE` where Chord hears its turns end, since the tool
   server the harness starts reads them from there. The captured
   environment and the account's directory reach the command too. A harness
   that mints its own id says so with `mintsOwnId` and is not given one.
   It then also needs `watch_terminal`, which learns the id once the
   harness has made it, from its records or from a file a hook writes, and
   reports it to the window; without it a terminal session never has an id
   and cannot be resumed. A session in Chord is told its id when the
   conversation opens, and needs no such watch. See [ids that the harness
   mints](#ids-that-the-harness-mints). The conformance checks do not
   exercise this watch.
3. Hand out the parts the harness has, and set the capability that names
   each. A harness whose turns are heard needs an installer. One that can
   run as a session in Chord needs a conversation protocol, and the
   conformance checks need a stand-in to play its conversation: one that
   speaks the Agent Client Protocol is played by the shared stand-in under
   its program's name, and any other needs one of its own.
4. Keep the code in modules whose names begin with the first word of the
   harness's id, so a harness with the id `grok-build` keeps its code in
   modules that begin with `grok`. The checks below count what reaches into
   such modules from outside, and the harness's id is written out nowhere
   else.
5. Add its id to the pattern the window's guard looks for, since the guard
   names the built-in ids and does not read the registry.
6. Add it to the registry's built-in list, after the others, since the list
   is the order harnesses are offered in. The list names the harness's
   module, which is one path into it from shared code, so the count the core
   guard lists for the file that holds the list rises by one. The window
   takes the harness from its description and needs no other change.

## The built-in harnesses

Claude Code, Codex CLI and Antigravity CLI each implement the contract in
code of their own. The rest of this page is what each does within it.

### Side by side

The start and resume commands below are for terminal sessions. Chord adds
`--no-daemon` only for Codex 0.156.0 or later. [Antigravity CLI
conversations](integrated.md#how-antigravity-cli-is-started) require
version 1.5.20 or later. [Workflows](#under-a-workflow) have additional
requirements for the tools a session can call.

|               | Claude Code                                                        | Codex CLI                                                | Antigravity CLI |
| ------------- | ------------------------------------------------------------------ | -------------------------------------------------------- | --- |
| Binary        | `claude`, on the login shell's PATH                                | `codex`, likewise                                        | `agy`, likewise |
| Start         | `claude --session-id <uuid>`                                       | `codex --no-daemon`, see [naming the session](#naming-the-session-to-its-tools) | `agy` |
| Resume        | `claude --resume <id>`                                             | `codex resume <id> --no-daemon`, see [naming the session](#naming-the-session-to-its-tools) | `agy --conversation=<id>` |
| Session id    | Chosen by Chord, known from the first byte                 | Minted by Codex; the core watches for it                 | Minted by `agy`; Chord's hook hands it over with the first prompt |
| Past sessions | Its transcripts under its configuration directory                  | Its SQLite index under its home                          | Its SQLite index under its folder |
| Earlier messages | Read from the session's transcript                              | Read through its own app-server, from the thread's turns and items | Read from the conversation's transcript |
| Account       | `CLAUDE_CONFIG_DIR`, its configuration directory                   | `CODEX_HOME`, its home                                   | `HOME` on macOS, a home of its own; none elsewhere |
| Session name  | The terminal title, stripped of the glyph and its own name        | The thread's name, else its title, else the first prompt | The conversation's title, else its preview |
| Fewer tokens  | `ENABLE_TOOL_SEARCH=true`, see [tokens](tokens.md#tool-search)      | Nothing                                                  | Nothing |
| Workflow      | `--append-system-prompt-file`, `--disallowedTools`                 | `-c developer_instructions=…`, `-c features.multi_agent=false`, `-c features.multi_agent_v2.disable_native_tools=true`; in Chord, the same in the thread's start | A new conversation's system message from its first-prompt hook; in Chord, appended to its system prompt through the message that opens the conversation |
| Chord's tools | `--allowedTools mcp__chord__<tool>…` for those that run without asking, see [the agent's tools](hooks.md#the-agents-tools) | An approval of each one's own in the server's entry | Approved by the hook before a tool |
| Mode          | `--permission-mode <mode>`                                         | `--ask-for-approval <policy> --sandbox <sandbox>`, with `-c approvals_reviewer="auto_review"` for Auto review | `--mode=<mode>`, or `agentMode` in the session's own `--settings` for Default |

### Accounts

Claude Code and Codex keep their login, their settings and their record of
past sessions in one directory, `~/.claude` and `~/.codex` by default, and
read another from the variable named above. An account in the settings chooses a directory or Default for each harness. Shared choices use equal directory values rather than account references, and a session under it is started with the
harness's variable set to the account's directory for that harness, so the
harness logs in, reads its settings and files its transcript there. An
account with no directory for the harness leaves the variable as it is, and
the harness uses its own. A manifest harness that names its variable is
moved the same way. Antigravity CLI has no such variable; only the
home moves its folder. So on macOS its variable is `HOME`, an account's
directory for it is the home it runs under, and its folder is `.gemini`
under that home, with the user's home given back to the commands its agent
runs, as [accounts](reference/settings.md#accounts) describes.
Elsewhere no account names a directory for it and every session of it runs
on the login of the user's own home. The past sessions a project lists are
read from the same directory. The core is given directories rather than names, so a
session on a remote machine runs under directories on that machine, and a
core drops a directory for a harness that no variable moves there, as a
window on macOS may send one for Antigravity CLI to a Linux machine.

An account holds its directories by harness id, in the core, in the
settings, on the way to and from the window and in the window, so a harness
added to the core needs no field of its own to have one, and nothing picks a
directory by a harness's name. In the settings file each account keeps them
under `directories`, and only that table is read for an account that has
it. Claude Code's and Codex's are also written under `claude` and `codex`
beside it, as copies for earlier versions of Chord, which read those keys
alone. They are read only from an account without `directories`, which is
what an earlier version leaves when it saves the file. That save keeps only
those two keys, so a directory for any other harness is lost then. An entry
for a harness this version does not know is kept as written. The
[settings reference](reference/settings.md#accounts) says which key to edit
by hand.

### Codex profiles

A Codex profile is a file named `<name>.config.toml` in an account's Codex
home, beside its `config.toml`, whose settings Codex takes over that
file's. A new Codex session can run under one, as [the sessions
reference](reference/sessions.md#codex-profiles) describes. The core lists
the files on the project's machine whose names are at most 64 letters,
digits, `-` and `_`, the first 64 by name, with the model, the effort and
the provider each file sets; a file it cannot read is listed with none of
them, and a session started under it fails with the reason. A profile is
only ever named from that list, never from text a session or a file gives.
A core too old to list profiles lists none.

Codex's app-server takes no profile by name, so the core reads the file
and gives its settings to Codex as `-c key=value` overrides, in a terminal
and in Chord alike. They come before every setting Chord gives the
session, so Chord's own win where both name one, and as overrides they
also win over the project's own Codex configuration. The file is read as
untrusted. One over 64 KiB, or one that is not TOML, starts nothing. Of
the rest only the settings that pass unchanged through any command line
are given, the first 64 of them in the file's order: a dotted key of
letters, digits, `-` and `_`, at most 128 characters, whose value is true
or false, a finite number, or a word of at most 256 letters, digits and
`-_.:/@+~` that starts with a letter or one of `/~_@` and that Codex reads
back as that same text. Tables give their settings one by one; arrays,
dates and every other value are left out. No quote, space, `<`, `>`, `&`,
`|`, `^` or `%` reaches a command line, so a Codex installed as a script
on Windows, which goes through cmd, is as safe as one installed as a
program. The settings Chord sets for a session are never taken from a
profile, with every key under them: the MCP servers, the approval policy
and who reviews approvals, the sandbox and permissions, the developer
instructions, the multi-agent switches, notify, hooks, the profile
settings themselves, the Windows settings, and whether the Codex home may
be a link. For a setting left out the session runs on what the account's
configuration says, and the core lists the keys of the first 64 left out
with the profile, which the palette counts and the status bar names.

### Naming the session to its tools

Every session is given a token Chord chose, in its environment as
`CHORD_SESSION`, with `CHORD_ROLE` beside it for a session that
follows a workflow, which directs the others, and `CHORD_WAKE` for a
session in a terminal whose project has the hooks on, which Chord
can wake once its turn ends (see [when the user writes to
it](orchestrator.md#when-the-user-writes-to-it)). The tool server and the hooks
read them, and every call they make names the session by its token; see
[who is calling](orchestrator.md#who-is-calling). Claude Code passes its whole
environment to the servers it starts. Codex passes a server only the
variables its entry names, so wherever a Codex session has the tool
server, from its project's configuration or named for a workflow, the
server is named whole on its command line, its command, its arguments and
those three variables to pass on, with the time a call of its tools may take:
the longest a wait sits, half an hour, and a minute more, where Codex's own
is a minute and would cut a wait short and leave its answer unread. An
in-Chord Codex session's thread gives the server the same time. A Codex
session started outside Chord keeps whatever its configuration
says, a minute unless the user set `tool_timeout_sec`. Named for a workflow where no
configuration names it, it is given the approvals the
[hooks](hooks.md#the-agents-tools) write: the server's own tools that
read, and those the window asks the user about every time, run without
asking, each by an approval of its own, and the rest ask as the user's
approval policy says. Named again
where the project's configuration has it, the command line says nothing
of approval, since Codex takes the command line over the project's file:
the entry there decides, as the hooks wrote it or as the user changed it.
Every other server asks as the user configured it, and the approval
policy is the user's.
An entry that named only the variables, for a server no configuration
names, would stop Codex from starting, so a session without the tool
server is told nothing of it. On Windows a Codex installed as a script is
not told the server either; see [under a workflow](#under-a-workflow).

Codex shows its model only the first few lines of what a tool server says
when it connects, until the model takes up one of the server's tools. So
wherever a Codex session has the tool server, it is given what the server
tells it, whole, as developer instructions, with a workflow's instructions
after them where it follows one: in a terminal on its command line, in
Chord in the message that starts or resumes its thread. A model that takes
up the server's tools reads it twice. A thread begun without them reads
them only once Codex next compacts it, as [under a
workflow](#under-a-workflow) describes. On Windows a Codex that runs
through the command interpreter, a script that is not npm's shim, is given
none of it, since what the server says runs over several lines and the
interpreter's line holds none.

Codex passes a server the variables its entry names from 0.47.0 on. An
older Codex takes the entry without a word and passes the server none of
them, so every call its sessions make names no session, and is taken for
one from [an agent Chord did not
start](orchestrator.md#who-is-calling). A session under a workflow could
then direct nothing, so one on a Codex older than 0.47.0 is refused in a
terminal, saying to update; the version is what `codex --version` prints,
and a Codex whose version cannot be read is started all the same. An
in-Chord Codex session gives the server the two variables' values in the
thread's own configuration rather than their names, and runs only on a
Codex far newer than that, so it needs no such check.

The Codex TUI by default runs its threads in a background server shared by
every TUI under the same `CODEX_HOME`, and that server starts the tool
server and runs the hooks with the environment of the TUI that started it.
A session's calls and hooks would then carry another session's variables.
So a terminal Codex session is started and resumed with `--no-daemon`,
which keeps its threads in its own process. The flag exists from Codex
0.156.0 on, and an older Codex refuses it, so it is given only where
`codex --version` says 0.156.0 or later; a Codex whose version cannot be
read is started without it. The version is asked once for each binary
until the file changes.

### Under a workflow

A session that follows a workflow is told the workflow's instructions on
every start and every resume, in a terminal or in Chord alike. Claude
Code adds them to its own system prompt, reading them from a file Chord writes for the session, with the same flags either way; Codex
takes them as developer instructions, the nearest setting it has. In a
terminal Codex has no setting that reads them from a file, so they go on
its command line; in Chord, they go in the message that starts or
resumes its thread. The file is made new for each session, readable by
its owner alone, and removed when the session's process ends. Each
Chord process keeps its sessions' files in a folder of its own, beside
a lock it holds for as long as it runs; the folder of a process that ended
without removing its files, because it crashed, is removed the next time a
Chord process starts a session under a workflow. On a filesystem that cannot
lock, sessions start all the same, and nothing is removed: the folder has
no lock, so no Chord process takes it for one left behind, and a Chord process that
cannot lock removes no folder at all.

Claude Code records the system prompt a conversation is first given and
sends that on every resume. A resumed session told something other than
what its conversation began with, a changed workflow or no workflow where
it had one, is started with that record turned off, so it reads what it is
told now.

Antigravity CLI is given them by the hook that runs as a new
conversation's first prompt is sent, as a system message that stays in
the conversation. A resumed conversation runs no such hook, so it is given
the instructions before its first prompt, or as that prompt where the
start gives none. It reads its tool server only from its global
configuration, so a session under a workflow is refused where that names
none of Chord's, and on Windows.

Codex keeps what a thread began with. Resumed, in a terminal or
in Chord, it reads the instructions its first turn was given, whatever
it is told now, until it next compacts the thread and puts what it was
last told in their place, and its subagent tools stay as they were then:
a thread started under a workflow that took them away is without them for
good, and one resumed under a changed workflow does not read the change
before it compacts.
Resuming it under no workflow, or with its subagent tools asked for, undoes
neither. A Codex session resumed under other instructions than it began
with, a changed workflow or none, says so over the session in one line,
Resumed as it began, until it is put away; a new session starts as the
workflow is now.

Where the workflow delegates only through Chord, Claude Code and Codex
lose their own ways of handing work to agents the user cannot see, and
Antigravity CLI's launch turns none of its own off. Claude Code is
started without `Agent`, its subagents, `Workflow`, its multi-agent
workflows, `SendMessage` and `ListAgents`, which reach other agents, and
`RemoteTrigger`, which runs agents in the cloud. Codex is started with its
multi-agent features off and its native collaboration tools turned off:
`spawn_agent`, `send_message`, `wait_agent`, `list_agents`,
`interrupt_agent` and `followup_task`, which a model on its newer
multi-agent version is given whatever the multi-agent features say. A
Codex from before that version passes over the second setting without a
word, and the first takes its multi-agent tools away. What remains is the shell, from which any harness could run
another copy of itself, and Claude Code's skills, some of which run in a
subagent of their own; the instructions tell the orchestrator to hand out
every piece with `start`.

Such a session has Chord's tools whatever its project was told
about live updates. In a terminal, where the harness's configuration for the
directory does not already point at the tool server, the server is named
when the session starts: to Claude Code in a configuration file of the
session's own, to Codex as one of its servers on the command line. An
in-Chord session is given the server whatever its configuration says, as
[sessions in Chord](integrated.md) describes. A machine with no tool
server does not start a session under a workflow, and says why.

On Windows a harness installed as a script that is not npm's shim runs
through the command interpreter, which ends a command at its first line
break, so no argument holding one reaches it. Claude Code's command line
holds only file names there. A Codex session under a workflow is refused
in a terminal on Windows however Codex is installed, saying so, and runs in
Chord, where nothing of the workflow is on its command line. A session with
no workflow starts as the table above says. A Codex that runs through the
interpreter is not told the server either: it starts the server from its
own configuration, which
passes the server none of the session's variables, and every call the
session makes names no session. Chord takes such a call for one
from [an agent it did not start](orchestrator.md#who-is-calling). Its tools
ask or not as the project's entry for the server says, as they do wherever
the project's configuration names it.

### Antigravity CLI in a terminal

Antigravity CLI runs as `agy`. A session starts it with one `--settings`
value of the session's own, which it lays over the user's settings for
that session and never saves. It trusts the session's folder where the
user already trusts that folder or the project it is a worktree of, so a
fresh worktree opens without a question; elsewhere `agy` asks in the
terminal. It turns on the terminal messages `agy` writes when it waits on
a permission and when it is ready for input. It gives no permission
rules, since a list there would replace the user's own for the session.
The mode goes as `--mode`, or in those settings for Default, the model as
`--model` where the start names one, and the first prompt with
`--prompt-interactive`. An effort the start names goes as `--effort`, on a
resume too, so the session runs at it, when it is one `agy` takes: `low`,
`medium`, `high`, `xhigh` or `max`. With none named, or one it does not take,
the session runs at what its model and the user's settings say. A resume
sets back an effort the user changed inside the terminal. A resume names
the conversation with `--conversation`. A session that works as one of the
user's own `agy` agents, a start and a resume alike, names it with
`--agent`, as [the agents](reference/settings.md#agents) describes.

The user's `toolPermission` setting changes what each mode does, and Chord
reads it from the same settings file and shows each mode's standing under
it; the [integrated sessions page](integrated.md) says where the standings
are used. Under `strict` every call asks, so Default, Accept edits and Auto
stand on one step. Under `always-proceed` nothing asks in those three, which
stand one step below the top of the scale, since a mode a session keeps
never stands at the top. Default is still the mode a session begins in
unless told otherwise, though under `always-proceed` it no longer asks
before a change. Under `proceed-in-sandbox` a command that runs in the
sandbox goes unasked and an edit asks as the mode says, so Accept edits
stands between Default and Auto; without a sandbox the setting's effect is
not known here. A missing file, or a value not known, is `request-review`,
the setting `agy` ships with. The window reads the standings when it starts,
so a change to the setting shows after a restart.

The [team command hook](teams.md#what-a-run-holds) denies a held
handover and leaves other commands to the mode. Chord does not start
team conversations or terminal workflows under `always-proceed` or on an `agy` older than 1.5.24
unless the older version uses `strict`. A version `agy` does not print
is let through.

`agy` takes no hooks and no tool server for one session. It reads both
from global files under `~/.gemini/config`, which it shares with the
Antigravity app, so Chord keeps its hooks and its server there, and under
each account's home that has been signed in or had a session started
under it, as [hooks](hooks.md#what-is-installed) describes. Hooks run only for sessions Chord started.
Only the command check runs for conversations.

What a terminal session does:

- Its id is minted by `agy` when the first prompt is sent, and Chord's
  hook hands it to the row then. A session closed before its first prompt
  has no id and cannot be resumed. See [ids that the harness
  mints](#ids-that-the-harness-mints).
- Its turns are heard from the hooks: a prompt, a finished turn and one an
  error ended. A permission and a turn the user cancels fire no hook, and
  are read from the terminal's own messages. A prompt the service refuses
  for its policy ends like a finished turn.
- It reaches Chord's tools through the global server entry. `agy` asks
  before every call of a server's tool, in every mode, so Chord's hook
  approves the calls of Chord's tools that run without asking, and every
  other call asks as `agy` would. It approves them only where the `chord`
  server the session reaches is Chord's own: the global entry runs this
  machine's Chord, and no project folder `agy` reads a session's servers
  from may hold another. Those are the folders `.agents`, `.agent`,
  `_agents` and `_agent` in the session's folder and in each folder above
  it up to the repository's root, or every folder above it outside a
  repository. None of them may name a server `chord` in any case, and none
  of them may hold a custom agent that names servers or agents of its own.
  The custom agents in `config/agents` under `agy`'s folder in the home are
  the user's own, installed by them, and are trusted with whatever servers
  and agents they name. A file in a project folder that cannot be read
  counts as naming one, and so does an agent whose frontmatter strays from plain
  YAML: top-level `key: value` lines with indented or listed lines under
  them, and no flow mapping, escape, quoted or complex key, anchor, alias,
  merge key, tab or unclosed `[`. A file that opens with no `---` line has
  no frontmatter, and `agy` skips it.
- A call of a server's tool goes through `agy`'s own `call_mcp_tool`,
  which names the server and the tool in its arguments, after the model
  reads the tool's description with `read_file`. Chord reads it as a call
  of the tool it names, in the session's history and in a conversation
  alike, so a call of `show` reads as Chord's `show`, and reading the
  description reads as reading a file.
- Its records give the project's past conversations, their titles, each
  conversation's history with the model each turn ran on, and the
  account's usage limits.
- It follows a workflow, as [under a workflow](#under-a-workflow)
  describes.

What it does not do:

- Off macOS it runs on the user's own login, whatever account the project
  is on: no variable moves its folder, only the home does.
- No mode, usage per turn or subagent is read of it, its slash commands
  are not listed, and its row is not named from the terminal's title,
  which says its state.
- Its conversations cannot go back, and no files are put back.
- On Windows nothing is installed for it, so its turns are not heard and
  it does not follow a workflow.

A conversation reaches Chord's tools through the same global entry and
calls them through `call_mcp_tool` too, which the window draws as Chord's
own tools, as it does for the other harnesses. A server given to a
conversation over the protocol is called by a name of `agy`'s own,
`mcp_<server>_<tool>`, which Chord reads the same way where the server is
its own. A permission request for a server's tool called through
`call_mcp_tool` names the tool and shows the arguments the tool itself is
given. One for a call by `agy`'s own name shows that name, since the request
does not say which server the tool is of. What Chord allows without asking
is decided by the call as `agy` makes it.

### Ids that the harness mints

Claude Code takes the id it is given, so a running session and the
transcript it writes are the same thing from the start. Codex mints its own.
After spawning it the core watches Codex's index for a thread started in the
project since the spawn, and reports it: every half second for as long as the session lives, since
Codex records the thread when the first prompt is sent, which may be a while
after the spawn. Until then the row has no id and no name: it cannot be
resumed and is not yet the app's own. A Codex row also polls the
index every couple of seconds for its name. An in-Chord Codex session
needs no watching: its thread's id comes with the session's ready event.

Antigravity CLI mints its own too, and creates the conversation only when
the first prompt is sent. Chord's hook writes the id to a file named for
the session as that prompt goes in, and the core watches for the file
while the session runs. An in-Chord Antigravity CLI session is given its
id when the conversation opens.

### What is quarantined

The indexes and Codex's session log, and Antigravity CLI's transcripts, are
the harnesses' own and move with their versions. Every line that reads one is kept apart, and every failure there
is an empty answer: a
project with no history, never a pane that will not open. Codex leaves an
old index behind when its schema moves; the newest is read.

The protocols the in-Chord sessions speak move with the harnesses' versions
too, and are read the same way, as [sessions in Chord](integrated.md)
describes, and so is what a past conversation said, which
[history](integrated.md#history) describes for each harness. Codex
generates its app-server's protocol from its own code for each version,
and a version can drop what an earlier one had. Everything Chord
reads from that protocol and writes to it, each method, field, status and
shape of an answer, is listed with the code, and a test checks each
against the schema the Codex installed on a developer's machine
generates, so what moved shows when Codex is upgraded. What Chord
does not use may come and go.

Antigravity CLI's protocol is the published Agent Client Protocol, whose
schema is kept with the code, and Chord's driver is held to it by tests that
need no network. What `agy` says and takes beyond the schema is held to a
capture of what the oldest version [Chord's conversations
need](integrated.md#versions) said. A newer `agy` is checked by [a run a
maintainer makes](testing.md#after-an-antigravity-cli-upgrade).
