# Sessions in Chord

Use Chord’s conversation view by choosing **In Chord** for a harness
in **Settings** › **Sessions**. See [sessions](reference/sessions.md)
for everyday controls. This page explains how Chord starts the harness
and handles its messages.

The core exchanges messages with the
harness process. The harness still supplies the login, tools and model.

Chord includes Claude Code, Codex and Antigravity CLI. An
[added harness](manifests.md) can also offer conversations through ACP.
Its manifest determines which operations are available. For example,
[Grok Build](grok.md) supports conversations but cannot fork them.

## How Claude Code is started

Claude Code runs in print mode with JSON lines in both directions, and
stays running for as long as its stdin is open:

```
claude -p --input-format stream-json --output-format stream-json --verbose
  --include-partial-messages --forward-subagent-text --replay-user-messages
  --include-hook-events --permission-prompt-tool stdio
  [--permission-mode <mode>] [--model <model>] [--effort <effort>]
  --session-id <id> | --resume <id> [--resume-session-at <entry>]
  [--allowedTools <Chord's tools that run without asking>]
  [--disallowedTools <tools>] [--append-system-prompt-file <file>]
  [--system-prompt-snapshot off]
  [--mcp-config <file>]
```

The partial messages are the text as it streams; the forwarded subagent
text is what a subagent says; the replayed user messages come back with the
ids they were sent with, beside the harness's own lines saying when it took
each; the hook events say when each hook ran and what it printed, which is
all that says why one failed; and the permission prompts come to the core
instead of being refused. The session id is chosen by Chord, as for
a terminal session. Chord's own tool server is attached to each
session when it is installed, through a configuration file written for the
session and removed when it ends, so it needs no entry in the account's
configuration. With the tool server attached, its tools that run without asking, as [the hooks](reference/hooks.md#the-agents-tools) list, are given as allow rules, `mcp__chord__notify` and the rest, as a terminal session's are. `--bare` is never used: it would skip the hooks, the
instructions and the MCP servers, and refuse the user's login.

With [list tools](reference/settings.md#let-claude-code-list-its-steps) on,
Chord sets `CLAUDE_CODE_ENABLE_TODO_TOOLS=1`. The stream and the transcript
pair each `TaskCreate` with its result to learn the task id. A subagent’s
result gives the id in its confirmation text. The agents in a session
share task ids. A successful `TaskUpdate` can rename, finish or delete
another agent’s step. The window receives the whole list of the agent
that created the step, even when the update repeats its current status.

Tasks survive compaction. On resume Chord reads the conversation and
its subagent transcripts to recover who created each task and which
steps belong together. A fork carries its source conversation but starts
numbering tasks from one again. The subagents of the turns it carries keep
their transcripts with the source, which the fork's transcript names, so
Chord reads them from there. `TodoWrite` supplies a separate list and
leaves those tasks alone.

The harness is also asked, through its environment, to say when its session
goes idle: after a turn, and after the turns that report the subagents it
left running. That is the moment nothing it began can still be at work. It
is asked the same way to keep the files it changes as they were before
each message of the user's, as its terminal does, so that they can be put
back, as described under [going back](#going-back). The entry to resume at
is given only when a conversation goes on from an earlier point than its
newest.

A model name, a mode, an effort and a session id are checked before they
go on the command line: letters and digits, and for a model name a few
characters of punctuation besides. On Windows a harness installed as a
script runs through the command interpreter, so nothing that interpreter
reads as more than a character may reach it.

The environment is the one a terminal session gets: the login shell's,
captured once, without the variables that mark a process as running inside
another Claude Code session. The account's configuration directory is set
when the session runs under an account of the user's own. Nothing that
signs in is passed: no token and no key. A session under an account that is
not signed in says so as an error, and the user signs in from the pane,
which runs `claude auth login` for the account, in a shell on the other
machine for a session there, or by running it in a terminal. Chord never signs in unasked and never holds the credentials; see
[sessions in Chord](reference/sessions.md#sessions-in-chord).

A session that follows a workflow is started as a terminal one is, with
the same flags: its subagent tools disallowed where the workflow delegates
only through Chord, the instructions added to its system prompt
from a file of the session's own, and, resumed with other instructions than
its conversation began with, the system prompt it recorded turned off. See
[harnesses](adapters.md#under-a-workflow). Such a session is not started where
Chord has no tool server to attach, and the start says so before
the folder is asked about.

## How Codex is started

Codex runs its app-server, which speaks JSON-RPC in lines on stdio and
stays running for as long as its stdin is open:

```
codex app-server
```

Everything else is said in messages. Chord introduces itself by
name, which Codex files the threads it starts under, then reads the
account, the models Codex offers and the efforts each takes, and the
user's configuration as Codex sees it from the session's folder, and
starts a thread in that folder, or resumes the one asked for without its
past turns, which the window reads apart, as described under
[history](#history). The thread starts with the
model, the effort and the mode the session asked for, and with approvals
sent to the window whoever the user's own configuration names to review
them. The thread's developer instructions, in the message that starts or
resumes it, are what the tool server tells a session in Chord, followed by
the workflow's instructions where the session follows one, and where the
workflow delegates only through Chord the thread's configuration
turns Codex's own subagent tools off with the settings a terminal session
is given. None of it goes on a command line, so on Windows too a Codex
session can follow a workflow this way. A start that names no mode runs in
the mode the user's configuration sets, which can be full access, and one
that names no effort runs at the effort the configuration sets, else at
the model's own default, which ready names. The thread's id is Codex's
own, known once the thread has started, so the start answers with none and
ready carries it.

A mode is Codex's approval policy and sandbox together, with who answers
what the policy asks: read only, which asks before it changes anything;
auto, which changes files and runs commands in the project and asks the
user before going beyond it; auto review, which works in the same
sandbox and has Codex's reviewer decide what goes beyond it; and full
access, which runs without asking while the session is allowed to edit.
Reading only keeps its sandbox and asks the user before a command can go
outside it, as [permissions](#permissions) describes. A user
configuration that sets another pair shows as that pair, such as
`untrusted, workspace-write`, which is not among the modes and which a
session switched away from cannot switch back to. Auto and auto review
keep the folders the user's configuration lets Codex write to and
whether it may reach the network. Codex takes the model, the effort and
the mode with each message, so a change of any is settled by Chord,
answers at once, and goes with the next message; a change made while a
message is on its way goes with the one after, and one a message carried
that Codex refused goes with the next.

A Codex session has three settings of its own beside these: its speed,
how much of its reasoning it summarises, and its web search. The speed is
Codex's service tier, standard or one of those the model lists beside it,
such as Fast, and goes with each message as the model and the effort do,
so a change applies from the next. A review, and a turn Codex starts by
itself to go on with a goal, run at the speed the last message carried. A
model that lists no such tier runs at the standard one, and the chip says
why. The summary is auto, concise, detailed or none, and also goes with
each message; a model that does not reason is sent none. Web search is off, cached, indexed or live, and is a
setting of the thread's configuration, which Codex reads only when the
thread starts, resumes or forks: a change of it applies from the session's
next start, and until then the chip and its menu say what it runs on. Each setting shows against Codex's own default: the standard
speed, no summary, and a cached search, or a live one in full access. A
session whose configuration turns Fast on shows the Fast chip from the
start. Nothing is sent for a setting that was not chosen.

The settings chosen for a conversation are kept with it, so a resumed,
restarted or forked session starts on them again. One put back to its
default is kept and sent as well, since Codex keeps the last speed and
summary with a thread and takes them up again when it resumes it. What the
configuration alone sets is not kept: a session started again follows the
configuration as it then is. Every Codex Chord runs has all three.

Codex's reviewer is a subagent of Codex's own that weighs the risk of each
request the approval policy would put to the user, a command outside the
sandbox, network access, a tool call that asks, and allows it or turns it
down without asking anyone. Chord tells the thread who reviews when it
starts or resumes it and with every message, and reads the mode back from
what the thread reports, so a thread the user's configuration sets to
Codex's reviewer with the same policy and sandbox shows as auto review.
A request it turned down or did not decide on in time shows in the
conversation as a warning with the risk the reviewer saw and its reason,
and the command it turned down ends as failed. The requests it allowed are
counted, and the turn's end says how many. A request it turned down cannot
be allowed from the window. A failed review, and a turn
whose reviewer turned down too many requests, show as warnings of their
own. The tool calls it answers include those of Chord's
own tools that ask as the policy says (see
[hooks](reference/hooks.md#the-agents-tools)), so in auto review a session may start
sessions in its own project, which begin in auto review too, act in
Chord's browser in sites the user is signed into, send to and stop its own
sessions, and type a command into a terminal, without asking the user. Nothing it decides reaches the user as a permission;
a question the agent asks the user still does. Codex's reviewer also
answers in a [team run](reference/teams.md#what-a-run-holds). While a session reads only, approvals go
to the user and the mode still shows as auto review. Chord warns once
when the user's Codex configuration forces its own reviewer while the
session reads only.

In a folder that is a linked worktree of a repository, git keeps the
worktree's index, branches and objects in the repository's own git
directory, which is outside the sandbox, so a `git add` or a `git commit`
there asks for approval. In Auto the user answers. In Auto review Codex's
reviewer answers unless the session reads only or a team run lacks a
confirmed [command hook](reference/teams.md#what-a-run-holds).

Chord's tool server is attached to each thread through the
thread's own configuration, under the name the hooks install it by, so it
needs no entry in the account's configuration. The thread gives the same
tools an approval of their own to run without asking as a terminal
session's entry does, the server's own tools that read and those the
window asks the user about every time, as [the hooks](reference/hooks.md#the-agents-tools)
list, and none to the server as a whole. Every other tool of it, the
plugins' tools among them, asks as the session's mode says: Codex's
question comes as a permission in the conversation, as for any other MCP
server, with Codex's choice to allow it for the rest of the session, and
the call waits on the answer. Allowing it from now on is not offered for
these tools: the server has no entry outside the thread for Codex to keep
that answer in, and it would end with the thread. In full access Codex
allows every call itself. The thread's configuration is read over the
project's, so an approval the user set in the project's entry does not
hold there. The servers the user's configuration names ask as it says.
Codex gives the servers it starts an environment of its own choosing, so
the session's token and role go into the server's entry, for a fresh
thread as for a resumed one: the token is Chord's, chosen before
Codex makes the thread's id, so the server knows its session from the
first call. See [who is calling](reference/orchestrator.md#who-is-calling).

The account is the home Codex reads from `CODEX_HOME`. An account that
needs an OpenAI login and has none says so with the same error as for
Claude Code, and the user signs in the same way, with `codex login`.
A message sent all the same starts a turn, which Codex retries for some
seconds and then ends as failed, saying why. A Codex older than the oldest
version Chord speaks to, one that refuses the introduction, and a
thread that cannot start or resume each end the session with an error that
says which.

A thread's goal is Codex's own, and Chord's requests about the
conversation's goal go to the thread through the session: a set clears the
thread's goal and sets Chord's in its place, and a pause or a resume sets
it paused or active. Codex tells each change to the goal, and a resumed
thread's goal is read once the session is ready. What it tells is kept
with the conversation's goal, and the window hears of the goal rather than
of an event of the session. A Codex without goals refuses each goal
request with its own error, which the request fails with, and its resumed
thread tells no goal: the goal Chord kept stays as it was, no goal goes to
Chord's judge in its place, and the session goes on as before. See
[goals](reference/sessions.md#goals).

## How Antigravity CLI is started

Antigravity CLI runs as `agy acp`, which speaks the Agent Client Protocol:
JSON-RPC in lines on stdio, for as long as its stdin is open.

```
agy acp
```

A session that works as one of the user's own `agy` agents adds `--agent`
and the agent's name, so `agy` runs that agent with its own tools, servers,
agents and model, and lists that agent's commands and skills. See
[the agents](reference/settings.md#agents) for which agents run so.

Everything else is said in messages. Chord opens the conversation with
`session/new`, or resumes one with `session/resume` and, where `agy` offers
no resume, `session/load`, and closes it with `session/close` where it
offers that. A load replays the conversation's history before it answers,
which Chord reads and does not draw, since the window has it from [the
history](#history). The conversation's folder is the session's own,
resolved, and no servers are given with it: Chord's tools come from `agy`'s
own configuration, as below. Where the session follows a workflow, its
instructions go in the `_meta` of the opening message, which `agy` appends
to its system prompt. A conversation resumed or loaded starts afresh in the
mode, model and reasoning effort `agy` keeps by default, so Chord puts the
session's own back as configuration options once it has opened, and the
session is ready only after that. A start that names no mode stays in the
mode `agy` opened on. A message sent while a turn runs steers that turn.

The conversation's goal is run by Chord's judge, whose lines go to `agy`
as prompts, as the user's messages do. A `/goal` typed in `agy`'s own
terminal runs a goal of `agy`'s that Chord does not keep. See
[goals](reference/sessions.md#goals).

The environment is the one a terminal session gets. Chord adds the session's
token, the role where the session directs others, and a view that says the
session is drawn as a conversation. Only the command hook runs for this
view. The driver handles the other events. It also sets
`AGY_CLI_DISABLE_AUTO_UPDATE`, so that the binary does not replace itself
under a session that is running. Chord adds no credentials.

Chord's tool server is not given in the messages. A server given there cannot
carry a time limit, and `agy` gives up on its calls after three minutes,
where Chord's waiting tools wait up to half an hour. The server is the
`chord` entry Chord keeps in `agy`'s global configuration, and it inherits
the environment of the `agy acp` process, so it knows its session. `agy`
asks before each call of a server's tool in every mode, so Chord allows a
call of its own tools that run without asking, by the rule its hooks apply
in a terminal, and puts every other request to the user. A session under a
workflow starts only where that entry is in place; another starts without
Chord's tools and says so.

`agy` does not ask whether a folder is trusted when it runs over ACP, and it
runs the folder's own hooks and servers all the same. So a session starts
only in a folder the user's own `agy` settings already trust, or whose
project they do. [Trust](#trust) says which folder the card names and adds
to that list.

### What Chord does in `~/.gemini`

Antigravity CLI keeps its settings, its records and its configuration in
`~/.gemini`, a folder it shares with the Antigravity app and IDE. Chord
writes three things there, each as text edited in place, so that every
other key and entry stays byte for byte as it was:

- the hook set named `chord` in `config/hooks.json`, and the entry named
  `chord` in `config/mcp_config.json`, which [the hooks](reference/hooks.md) describe;
- a folder in `trustedWorkspaces` in `antigravity-cli/settings.json`, only
  when the user trusts that folder from Chord.

It reads the index of conversations, opened read-only, to list the past
conversations, and each conversation's transcript, to draw its history and to
judge whether it is large and cold enough to go on from its notes. It reads
the Markdown agents in `config/agents` and in each `.agents/agents` folder
from the project's up to the repository's root, which [the settings'
Agents tab](reference/settings.md#agents) lists. It runs `agy models` to read
the models and efforts it offers, which reaches no model and spends no quota.
It never writes the sign-in, the rest of the settings, the Antigravity app's
own folder, or a folder's `.agents`, which a team commits. Under an account
whose directory is a home of its own, all of this is in `.gemini` under that
home instead, as [accounts](#accounts) says.

### Accounts

Nothing but `HOME` moves `agy`'s folder. On macOS an account's directory for
it is a home of its own: a conversation under the account runs `agy acp`
with `HOME` set to it, reads its mode from the settings there, and lists
its models, reads its limits and its past conversations under it. Its
commands get the user's home back through a zsh startup folder of Chord's,
as [accounts](reference/settings.md#accounts) describes with what an
account does and does not share. Elsewhere every project runs on the one
login of the user's own home, whatever account it is on. The user signs in
by running `agy`, or `HOME=<directory> agy` for an account, in a terminal;
Chord never drives a sign-in. A conversation under an account whose home
has no login is not started and says how to sign in, and a session that
finds none otherwise says so as an error.

### Versions

Chord's conversations need Antigravity CLI 1.5.20 or newer, the oldest that
the terminal sessions, records, limits and protocol driver were verified on.
Where the version cannot be read, nothing is held against `agy`. An older
`agy` shows that on its row of [the setup](reference/settings.md#setup) with
a line to update it, and a conversation on one does not start, saying so.
Chord sets `AGY_CLI_DISABLE_AUTO_UPDATE` for conversations only, so the user
updates `agy` by hand. A terminal session starts as before. The protocol's
shapes, and the things of `agy`'s own that Chord depends on without the
protocol saying so, are held by [a check a maintainer runs after
upgrading](testing.md#after-an-antigravity-cli-upgrade).

Antigravity CLI uses the same `PreToolUse` hook for `run_command` in a
conversation and a terminal. To start or join a [team run](reference/teams.md#what-a-run-holds)
as a conversation, the account needs the current hook set and Chord's
daemon. The same version and permission checks apply to both. Chord
warns when the hook is missing and the mode can run commands unasked.

## MCP Apps

Claude Code, Antigravity CLI and Codex share an inline host for
[the MCP Apps protocol](https://github.com/modelcontextprotocol/ext-apps/blob/main/specification/2026-01-26/apps.mdx).
The window receives a handle to a view in the running session. The core
marks only a confirmed call to Chord's `present_app` for automatic
startup. The conversation must be on screen and the window must have
room for another view. Other views wait for Open. The window keeps up
to three running views mounted even when the thread scrolls past them.
[The conversation reference](reference/sessions.md#mcp-apps) covers
closing a view and what happens when the view is unavailable.

Where the frame shares the window's process, as in WebKit, a script
that never yields can freeze the window. The same applies to a presented
HTML page. Reloading the window or restarting Chord leaves past apps
stopped.

The core reads up to 80 characters of the page title as plain text for
the heading. A view fetched through Codex shows the tool name until the
page is available.

After initialization the sandboxed view receives the arguments
and result, including structured content and tool metadata where available.
It can report its height. Close app asks it to tear down and waits up to
half a second.

A view has 15 seconds to start. A script that blocks the window also
blocks that timer. The desktop separately watches for
[a window that stops answering](reference/sessions.md#when-a-page-stops-answering).

### Self-contained views

A successful MCP call can return one embedded resource with a `ui://` URI,
a MIME type of `text/html;profile=mcp-app` and HTML in `text`. A URI in
the result's `_meta.ui.resourceUri` must match. Chord passes the other
content to the view without the resource blocks.

- Claude Code can turn an embedded resource into text. Chord recognizes
  the label `[Resource from SERVER at URI]` only when the server matches
  the call and the URI matches the metadata of that single result.
  Claude Code omits the original MIME type from this label.
- Antigravity CLI gives the server and tool separately through
  `call_mcp_tool`. A direct name such as `mcp_chord_present_app` could
  also mean the tool `app` on `chord_present`, so it waits for Open.
  Chord reads MCP content from the ACP call's
  `rawOutput` or its wrapped content blocks. A plain text description of
  a resource carries no view.
- Codex can include the resource in the completed call's result.

All three can also call Chord's `present_app` tool in a conversation
where Chord's server is available. The tool takes a `resource` with
`uri`, `mimeType` and `text`, and optional objects `arguments` and
`structuredContent`. It validates the supplied resource and returns a
text acknowledgement. The session pairs that acknowledgement with the
input of the same call. A reads-only session may offer this local view
because it has no tools and changes nothing. The harness's ordinary
approval policy still applies.

The core keeps eight self-contained views per session. HTML and results
each have a limit of 256 KiB and arguments 64 KiB. Claude Code keeps up
to 16 pending MCP inputs of up to 384 KiB each. A harness that truncates
a call or drops the resource can leave only the ordinary text step.
These views have no server access. Chord starts no additional server and
reads no address or file named in the input.

### Resources read through Codex

For a successful MCP call without an embedded view, Codex 0.178.0 or
later is asked for the named server's tools with `mcpServerStatus/list`
on that thread. The tool's `_meta.ui.resourceUri` must name a `ui://`
resource and agree with any URI on the call. The core keeps up to 16
such views per session. Opening one asks the same thread, server and
environment for `mcpServer/resource/read` with the original call id.
The HTML limit is 1 MiB, the input and identifiers together 64 KiB
and the result 256 KiB.

Views offer no follow-up tools while the session reads only, is in Plan,
or is in a team run. The core checks these restrictions again when a call
is sent, including after the question opens. A refused call says why in
the conversation.

This view can request one tool call at a time. Chord offers only the
server's app-visible tools, excluding connector tools, and sends an
approved call through `mcpServer/tool/call` with the original routing.
The view supplies only the name and arguments. See
[MCP Apps in a session](reference/sessions.md#mcp-apps).

## The mode a session starts in

A session starts in the mode a terminal session of its harness would start
in, chosen by the harness from the user's own settings, and the window shows
the mode the harness says it runs in. Chord names a mode at the start
in four cases only. A session that starts again, or a conversation resumed
or reopened in Chord, names the mode it last ran in in Chord, which the
window keeps for each conversation; one reopened before anything was said
in it starts afresh, in the mode kept for the conversation it leaves. A
Claude Code conversation resumed with no such mode names the one its transcript last records, the way Claude
Code's terminal resumes a conversation, since its stream would start one as
a new conversation. A new conversation another session started names the
mode its starter gave it, the starter's own as far as its harness has it, so
it begins in no more than the session that started it (see
[orchestrator](reference/orchestrator.md#what-the-user-is-asked)). A new session the
user starts names the mode the user last chose for its harness, as
[below](#what-a-new-session-starts-on) describes. None is ever bypassing
permissions, nor any mode a session cannot be switched to; those are left
to the harness's own settings. Nothing else names a mode, so a start never
grants more than those settings would in a terminal, than the user chose
themselves, or than the session that started it held then, and every tool
call that asks is answered in the window by the user.

For Claude Code that is the `permissions.defaultMode` of its settings,
which a stream session takes from the same files as the terminal, with
the same rule that a project's own files cannot grant auto or bypassing
permissions. Where no setting names a mode, the terminal of a recent
version starts in auto for an account that may use it, and the stream in
Default, so such a session asks where a terminal one would not. The rules
the user allows in those settings apply before anything is asked of the
window. A Codex session takes the approval policy and the sandbox of the
user's configuration.

Chord reads the user's `toolPermission` for Antigravity CLI and shows each
mode's standing under it, as [the adapters page](adapters.md#antigravity-cli-in-a-terminal) says.

Antigravity CLI's terminal starts in the `agentMode` of the user's settings,
which is Auto where they name none, but its ACP server opens every
conversation, a resumed one too, in Default. So an Antigravity CLI session
that names no mode is put in the mode that setting gives, where the agent
offers and takes it, and goes on in Default without a notice where it does
not, as the terminal does for an account that has no Auto.

The window keeps the mode each conversation last ran in by the
conversation's id, only while it is one the harness offers to switch to. A
terminal session that resumes the conversation starts in that mode, as
Claude Code's permission mode or Codex's approval policy and sandbox,
since the harness's own record of a conversation holds only what its
terminal wrote. The window cannot see a terminal's mode, and Claude Code
writes down the mode its terminal ran in only as it shuts down, on a quit
or a hang-up, having written the one it resumed in as it started. So the
window keeps its record while that terminal runs, and lets it go once the
run has shut down by itself: the harness's own record of that run decides
the next start. A run that was killed, as a stop on Windows or a crash
ends one, wrote nothing down, and the window's record decides the next
start. A record still held by a terminal run when the window starts is
let go, since the app's quit hung up on that run. The same goes for a
[limit kept from the conversation before](reference/sessions.md), which a
terminal is started under and holds.
A mode kept for a conversation is that conversation's own, and no
conversation takes another's.
An added harness can have [Chord permission modes](#chord-permission-modes)
when the session host offers them. Its mode chip then stays visible even
at the default. It shows the effective mode and explains a parent limit
or a read-only role. The menu names the agent and explains that Chord
can review only the requests the agent sends.

Changing the mode on the composer's chip changes it at once and is kept
the same way. The mode's menu lists the modes from the one that may do
least to the one that may do most, each with its whole name and a line on
what it does. The chip has a word or two for it, such as Edits for Accept
edits and Bypass for Bypass permissions, and an icon: a lock for a mode
that changes nothing, a shield for one that asks or keeps to some bound, and
a warning for one that runs anything unasked, which is Bypass permissions
and Codex's Full access. Its title has the whole name.

The composer's chips are the model, the effort and the mode, in that
order, and after them going on and the workflow. The model's chip is
always there. The effort's is there whenever the session has an effort,
because the harness names no default effort. The mode's, the workflow's
and going on's show while their value is away from the default: a mode
that asks before anything changes, no workflow, going on off. At the
default a chip is behind the `+` chip (with agents and teams on, the
workflow's is not offered there), and it goes again once the value is
back at the default and the pointer and the keyboard have left the chip
row; while either is in the row, or a menu of it is open, no chip is
taken away, so nothing moves under the pointer. The one exception is the
workflow's with agents and teams on: once the workflow is left it has
nothing to pick, so it goes at once. The model's says Default before the
model's name while no model is chosen for the session, which then runs
on the one the harness's own configuration names. In a Codex session
given none, picking the model Codex already runs on chooses nothing, and
the chip still says Default; picking it back after another model chooses
it, and the chip names it alone, though the session runs on the same
model as before. So Default means that no model was chosen, not that the
session runs on the configured one. The effort's chip is there only
while the model takes an effort, lists the efforts the harness says that
model takes, from the least to the most and each with the line the
harness gives for it, Codex's own words for ultra among them, and always
names the one the status bar names. It shows the level alone, such as
High. The agent pane's header names the model by the same name the
model's chip uses, never its id. An effort set with the harness's own
command is shown but is not the one a new session starts on; only a pick
on the chip or the status bar is.

The chips keep to one line at every width, with Send at its end. What
the line has no room for goes behind the `+` chip, which then says how
many settings it holds, and comes back when there is room again. They go
in this order: first a chip there only while the row is in use, then going on,
what the context takes, the effort, the workflow and the agent. After
those the model's name is cut short, and only then does the mode go, so
the model and the mode stay longest. While the session reads only, the
mode's chip drops its words Reads only before any of these go, and is then
cut short rather than put behind the `+`. A switch that is a harness's own
goes before all that are set. What the context takes is a share, such as
42%, with the tokens in its title; it is not counted, and behind the `+`
it is the last line of the menu. It comes back into the row as soon as a
chip that went after it leaves room for it, as do the words for a model
the next turn runs on. The words for a model the next turn
runs on, and the folder a command runs in, stand on a line over the row
while it has no room for them.

Going on after a limit, and a workflow while agents and teams are off,
sit behind one `+` chip on the composer while they are at their default;
each shows as a chip of its own once set. With agents and teams on the
`+` offers no workflow, and the workflow's chip shows only for a session
that follows one, to leave it. The `+` opens a menu of what it holds.
The settings there is no room for come first, each with what it stands
at, then the ones that can be added to the row, the mode among them, by
name alone, and then, under a rule, what opens something: a goal and a
review. Picking a setting opens its menu, from its chip where the row
has room for that and from the `+` otherwise. Every menu of the row
keeps inside the composer. The composer's box says `Message` and the
harness's name until something is typed. Mode, effort and going on keep
their shortcuts, and a change by shortcut to a value away from the
default shows the chip. Every chip stays a stop on Tab.

A thread gives its messages no time each. A quiet time stands between them
where more than five minutes passed, or the day changed, before the next
one, and the exact time shows on hover.

A mode the harness was asked to start in and did not, such as auto where the
account or the model has none, is said in a notice, and the session runs in
the one the harness chose. A session another started is switched instead to
the nearest mode below the one it was given that its harness offers, said in
a second notice, so it runs in neither more than it was given nor less
than it may. A mode from the harness's own settings that it does
not offer to switch to, such as bypassing permissions or a Codex approval
policy and sandbox that make none of its modes, is shown on the chip in
plain words, Codex's untrusted policy with a workspace-write sandbox as Ask
first, and once another is chosen it comes back only in a new
session.

Beside its mode, whichever it is, a session can read only: as the agent it
works as sets it, as its team's run holds it, or as the user turns it on
with the switch at the foot of the [mode
menu](reference/sessions.md#sessions-in-chord). Neither changes the other.
The agent is told it reads only and is to change no files, by editing them
or by a command it runs, and Claude Code is refused its own tools that
change files, Edit, Write, MultiEdit and NotebookEdit, whatever
the mode allows. A command it runs is left to the mode, as are the tools
that watch, read or stop a command running in the background, its tools
that only read, a subagent, whose own calls are held to the same, and Chord's own tools that change no file of the project and reach nothing
outside Chord, such as notes, note, sessions, read, wait and
selection, and the tools of a [team's run](reference/teams.md#the-runs-tools), `plan`,
`gate_add`, `keep`, `hand_over`, `verdict` and `gates`. A session that leads a team's run while agents
are switched on also has start left to the mode, since the run starts only
its team's agents, and send and stop where the session they name is a
member of its run. Any other tool is put to the user whatever the mode or
the allow rules say, and the ask says the session reads only and that
allowing it lets the session change files. That covers a server's tool,
Chord's browser tools that read a page, start, send and stop in a
session that leads no run, and a lead's send or stop to a session outside
its run, or one whose id it names too little of to tell from another
member's. Codex runs
each turn in its read-only sandbox, in which a command that only reads
runs as it would, and its asks to change files are turned down without
asking the user. A command it asks to run outside the sandbox is the
mode's to answer, as with reading only off, and approving it lets the
command run outside the sandbox, where it can change files. An ask to
widen the sandbox, and a server's tool other than Chord's own that
change no file and reach nothing outside it, reach the user saying the
session reads only. A Codex lead of a team's run is not asked before the
start, send and stop its run leaves to it, on the conditions [what a run
holds](reference/teams.md#what-a-run-holds) gives. Reading only can be turned on and off while the session runs, and
the window hears which. Turned by hand, it stays so when the session goes
on with no agent, and an agent picked then decides it again. In the lead of a team's run that holds it to
reading only, Chord refuses to turn it off until the run ends.

What reading only comes to depends on the mode beside it. In Claude
Code's Bypass permissions the edit tools are still refused, but every
command runs, so only what the agent is told keeps one from changing
files. In Codex's Full access, reading only keeps the read-only sandbox
but uses the on-request policy, with the user answering. A command that
needs more permission asks; a file change is refused. The mode stays
Full access, and its chip says Reads only. Waiving an approval changes no
reading role. In Auto review the questions come to the user rather than
to Codex's reviewer. Antigravity CLI reads only by its Plan mode: it
works in Plan meanwhile, and goes back to the mode chosen once reading
only ends. A harness added by a [manifest](manifests.md) is held by the
mode its manifest names for it, else by turning down each edit it asks
about, which holds only in a mode that asks before one.

In a Claude Code or Codex session in Chord, Chord's own tools that only
change what the viewer shows, show, diff and present, and a plugin's tool
that [says it only reads](reference/plugins.md#tools) run without asking in every
mode, whether the session reads only or not.
Chord allows them itself in Claude Code, which would otherwise ask about
every server's tool in its default mode, and a Codex conversation runs
them without asking. A deny rule of the user's own for one of them still
holds: Claude Code takes a denied tool off the agent's list before Chord
is asked.

## What a new session starts on

A new session the user starts, in Chord or in a terminal, starts on the
model, the effort and the permission mode the user last chose for its
harness, each where one is kept, and otherwise on the harness's own default
for it. An in-Chord session is started with all three, and its chips
show them from the first frame, until the harness says what it runs on. A
terminal session is started with the model and the mode, on the flags its
start already takes for them; a terminal takes no effort from Chord.

A new Codex session also starts on the speed, the summary and the web
search last chosen, each where it differs from what the user's
configuration gives. A terminal Codex is given them
as settings of its configuration on its command line, the tier as
`service_tier`, the summary as `model_reasoning_summary` and the search as
`web_search`, and Codex's own `/fast` changes the speed there. A session
under a Codex profile takes none of them, as its profile's file says its
own.

What is kept is the user's own choice: a model, an effort or a mode picked
on a conversation's chips once the harness runs on it. Only the window makes
those picks, so only they can keep a mode that lets the harness do more
without asking. A Claude Code terminal's hooks report its mode, and a
switch they report after the first mode they reported for its run is kept
only where it lets the harness do no more than the mode kept now, Default
standing in for none kept: what the hooks report can be written by any of
the user's processes, so it can narrow what new sessions begin in and
never widen it. The mode a run began in, the harness's own default, a mode
a harness fell back to, the model a workflow sets and what a session
another started was given are not choices and change nothing.

Plan, bypassing permissions and Codex's full access are never kept: a new
session does not begin unable to edit, or unguarded, because of where the
last one stood, and choosing one leaves the mode kept before. The rule
holds where the choices are used as well as where they are made: the core
refuses such a mode in the settings file, the window takes none from the
file, and a start names none, so a file that names one, written by hand,
by a harness's shell or by a later version, starts nothing in it. Claude
Code's default model, chosen on the chip, keeps no model, and the settings
let go of everything kept for a harness, as
[settings](reference/settings.md#sessions) describes. The choices are kept for the
machine in the settings file, by harness.

They are kept per harness, not per account or per project, so they follow
the user into every project and account. What one account or project
cannot take is settled when a session starts, and never changes what is
kept. A model the harness does not offer the session's account starts it on
the harness's default model, with a notice: for Codex the model its own
configuration names where it offers that one, else the one it marks as
its default, else the first it offers. Once a session under an account
has said which models it offers, a new one under that account, while the
window is open, is started on the default without asking for the model
first. A mode the harness does not take, such as auto where the account or
the project's settings give none, is switched to the nearest narrower
mode the harness offers, with a notice, as for a session another started.
An effort the model does not take is switched to the nearest lower one it
does, lower as the harness orders its efforts, so a model without ultra
runs at the deepest effort below it that it takes, max where it has max,
and a model with none lower at its least. The chips then show what the
session runs on. A resumed session goes on as its conversation
did, a session another started begins as its starter says, and a session
that follows a workflow takes the mode and the effort but runs on the
model the workflow sets. A session under a [Codex
profile](reference/sessions.md#codex-profiles) takes the mode alone and
runs on the model and the effort the profile's file sets. It does not
tell new sessions which models the account offers, and a model or an
effort picked in it is not kept.

## Trust

In a linked worktree, including a folder inside one, Chord asks to trust
the main checkout of the repository. The card names both the session's
folder and the folder the harness will record. It shows where a link leads
and explains how the answer applies to other worktrees, including later
ones. The core checks the choice again before writing. A different folder
needs a fresh answer. A window or host without this check can record only
the session's own folder.

Chord checks that the worktree and repository name one another in Git's
records, as described below. A `core.worktree` setting cannot establish
that link. Chord asks about the session's folder alone when it cannot
verify the link or the main checkout is Chord's own folder, a folder
inside it or a folder above it.

Claude Code's print mode skips its own trust question. A trusted folder's
hooks and MCP servers can run. Before starting a session, Chord reads the
`hasTrustDialogAccepted` entry in the account's state file. Only `true`
records trust. Claude Code can write `false` before asking, so it counts
the same as a missing entry. Trust can come from the folder itself, a
folder above it or the main checkout of a linked worktree. Claude Code
uses the main checkout's record when loading project permissions in a
linked worktree. Without an account, Chord uses the
state file in the `CLAUDE_CONFIG_DIR` the process starts with, or
`.claude.json` in the user's home when that variable is unset. The tool
server's entry and the hooks' check of it use the same file. The window
asks before starting in an untrusted folder. Chord creates nothing for
the session, including the account's folder, before the user agrees.

Codex keeps the same answer in its configuration, as a `trust_level` for
a folder in the `config.toml` of its home. That is the account's home, or
for a session under no account the one Codex itself runs with: the
absolute `CODEX_HOME` of the environment the Codex process starts with,
else `.codex` in the user's home. That one home is also where the history
list, a past session's title, the watching of a terminal Codex session and
the trust copied to a new worktree are read and written, so they agree with
the home the harness runs with when the app was launched from the Dock.

The folder's own Codex record decides when there is one, and only
`trusted` is a yes. A folder with no record of its own takes the record of
its repository's root, and a folder between the two counts for nothing.
An existing Codex record for the folder or worktree, or a root record
without `trusted`, keeps the question local to the session's folder.
The root is found from the nearest folder at or above it with a `.git`,
passing over a `.git` folder that holds no repository. When that `.git` is
a folder, its folder is the root. When it is a file, the folder is a root
only through being a linked worktree: its git directory sits in the
`worktrees` folder of the repository's common git directory and names the
folder back, and the folder holding that common directory has a `.git` of
its own that leads to it. That folder is the root. Any other checkout with
a `.git` file, a submodule or one whose git directory is kept elsewhere,
has no root, and only its own record counts.

Codex looks up the resolved path first, then the path as given. On
Windows it ignores differences in ASCII letter case, preferring a key
in lowercase. Copying trust to a new worktree leaves existing decisions
under either spelling alone.

Antigravity CLI lists resolved paths in `trustedWorkspaces` in the user's
settings. Chord starts a conversation without asking when that list names
the session's folder or the project whose linked worktree contains it.
Chord checks the link in the same way when reading and granting trust.
A yes adds the exact path checked against the card.

The chats folder is the one folder Chord answers for itself, for each of
the three harnesses. The core checks it at every start, whatever the
harness already trusts. While it holds only what Chord wrote there, the
session starts with the folder trusted for that session alone: Codex is
given a `projects` setting on its command line, and Claude Code and
Antigravity CLI do not ask when driven this way. Otherwise the error names
the files in it that Chord did not write, and the window shows them on its
card. The trust command for the chats folder records nothing; it lets the
next start of that harness under that account go, while the folder holds
no more than the files the card named. See
[the chats folder](reference/sessions.md#the-chats-folder).

Running harnesses, the user's own terminal sessions among them, read and
rewrite the same state file. Chord reads it right before it
changes it, and writes it whole to a file beside it that is then moved
over it, so a reader never finds it half written. A link to the file is
followed, and the file keeps its permissions. A file of its own that a
write cut off by a crash left beside it is removed by a later write. Within one app or daemon,
a trust write takes turns with the hooks' installs and removals, which
write the same file, so none of them loses another's entry. A harness
running at the same time does not take turns with Chord, so its own write
can drop a trust Chord has just recorded, and the folder is then asked
about again.

## Commands

A session is addressed by an id the core gives it at the start, routed by
path like a pty's, so a session on another machine runs through its daemon
the same way.

| Command | What it does |
| --- | --- |
| Start | Starts or resumes a session in a project, with a model, a mode, an effort, an account and, for a session that follows a workflow, its instructions, or forks a running session's conversation as described under [forking](#forking). Answers with the session's id and the conversation's id where Chord knows it then, or fails because the folder is not trusted or no tool server can reach a session under a workflow. |
| Trust | Records trust for the folder named on the card or grants one start in the chats folder. |
| Send | Sends the user's message, with any images, under an id the window chose: a UUID it has not used in the session. It may name questions the harness waits on that the message answers instead. Each one still open is settled with no answer in the same step as the message is written, and the harness reads the message as the user's reply in the same turn. Claude Code takes a message so. Codex takes it while its running turn waits on those questions and nothing else: the waiting messages are steered into the turn, and once Codex says it took the message, each question is declined with no answers, so the turn goes on and reads the message at its next step. A steer Codex refuses leaves the questions open and the message waiting for the turn to end. Otherwise the questions stay open, as they do when the message is held to go later, behind a command of the user's or its record. A question already answered or withdrawn is left as it is, and the message goes as any other. |
| Taken | Says what became of messages other devices sent to a session, by the session's token and the messages' ids: `held`, `handing`, `given`, `passed`, `refused` or `unknown`, as described under [messages from another device](#messages-from-another-device). It leaves out an id it does not know. A message that waits for a run is handed over where the session has one. |
| Interrupt | Stops the running turn. Messages already queued stay queued, and so does the record of a command the agent offered, which starts its turn after. |
| Send now | Sends every message that waits for a turn now, in the order sent, as described under [sending now](#sending-now), and answers whether the turn was stopped for them, takes them in, or found none waiting. Fails saying why while a request waits for an answer, while the conversation is being compacted, when no turn runs, or when nothing waits. |
| Run | Runs a command the user typed with a leading `!`, under an id the window chose: a UUID it has not used in the session. It waits for what was sent before it, as described under [commands the user runs](#commands-the-user-runs). Fails with nothing to run, or while the session goes back. |
| Stop command | Stops the user's command that runs. Fails when it does not run. |
| Withdraw | Takes back a message, or a command of the user's, the harness has not taken yet, which then ends as withdrawn. Fails once the harness has taken it, or once the command runs. |
| Compact | Compacts the conversation, the way the harness does it, with what the summary should keep where the harness takes that. Claude Code is sent a compact command as a message of its own, with those words after it, and Codex is asked to compact its thread, refusing words since it takes none; either way the turn it starts names no message of the window's. Antigravity CLI is sent its own compact command alone, between turns and once the conversation has a turn done behind it, refusing words since it takes none; the turn is told as it is sent, so a message sent meanwhile waits for it. |
| Review | Asks the harness to review code, for a harness that reviews: the changes not committed, the branch against a base branch, one commit, or the user's own words saying what to look at. Codex is asked to review in its thread, and the turn the review runs in names no message of the window's; it is told as it is sent, so a message sent meanwhile waits for it. Fails while a turn runs, before the harness is ready, for a harness that does not review, and with no branch, commit or words where the target needs them. |
| Answer | Answers a permission request with one of the choices it offered. |
| Reply | Answers a question the harness asked: for each question, the options picked or, where the question takes them, the user's own words. It can also decline to answer. |
| Configure | Switches the model, the mode or the effort, each that is given, all within 45 seconds, which is less than a call to another machine waits. A change that would be asked for once that time is up is not asked for at all. Answers with what the session now runs on. Codex takes the change with the next message. |
| Snapshot | Says what a window that comes to the session late needs and no transcript holds: the session's state and whether a turn runs, its settings, what the harness said it offers when it was ready with its commands as they now are, every permission request and question still waiting for an answer, the messages no turn has taken yet, the user's commands that wait or run, the running one with its output so far, the list of steps the main agent made since the user last wrote, for a phone to show where its history lacks it, the account's limits as they were last told, every task still running, a subagent, a command in the background or another, as its start went out, and for a conversation it resumed when this run of it began. It answers once every event that went out before it has, so it reflects those events and none after. |
| History | Reads what a conversation said and did before, from where its harness keeps it, as described under history. It is addressed by the project's path and the conversation's id rather than by a session, so it needs no session running. It answers with none for a harness whose history is not read, and fails with why where the harness could not read it. A client that knows the conversation only by its row may name the account instead of giving the folder, and the history and its images are then read from that account's folder for the harness; a folder given wins, and an account no settings name fails. A machine that reads them so says `historyByAccount` in the `can` of its answer to a `hello`; one that does not say it passes over the account and looks in the folder for the harness's own, so a client does not ask it for the history of a session under another account. |
| Points | Says where a session's conversation can go back to: each message of the user's in it as the harness keeps it now, oldest first, whether the conversation can go back to before it, with why where it cannot, and whether the files can; or why none can. |
| Preview | Says what putting the files back as they were before a message would change, as the harness's own dry run says: the files, and the lines that would come back and go. Changes nothing. Fails, in the harness's words, where it cannot put them back to there. |
| Go back | Takes a session at rest back to before a message of the user's: the conversation, the files the user was shown in a preview, or both, as described under [going back](#going-back). Answers with the session that goes on, the same one or one started again, its conversation's id, the files put back, and why a conversation that was to go back goes on whole where it does. Fails, with nothing changed, where it cannot go back there, or where the files to put back are no longer those shown. |
| Undo | Undoes going back that started a session again, while nothing has gone on in it since, and answers as going back does. Fails, with nothing changed, where it cannot. |
| Held | Says whether a conversation is held at the point it went back to, as described under going back. Like history, it is addressed by the project's path and the conversation's id, and needs no session running. |
| Stop | Closes the harness's stdin, which ends the conversation. A harness still there a few seconds later is asked to end, and one still there after that is killed. |

Events can name an id before the command that hands it back has answered:
a session's first events can arrive before the start does. The window
keeps the events of an id it does not know yet, and plays them once it
does. Since the window chooses a message's id before sending it, the events
that name a message never come before the window knows the id.

The conversation's id is known at the start only where Chord
chooses it, as it does for Claude Code, or resumes one. A harness that
makes its own ids, as Codex does, has none to give yet. The ready event
carries the harness's id in either case, and that is the one to keep for
resuming.

## Permissions

A permission request offers its answers, each with what it remembers in
words the window can show:

- **allow**: this call only;
- **allow for the session**: this call, and what the offer remembers for
  as long as the session lives;
- **allow always**: this call, and what the offer remembers from now on;
- **deny**: not this call, and the turn goes on, with a message for the
  harness where the offer takes one;
- **cancel**: not this call, and the turn stops.

A choice that would remember something is offered only when the harness
said precisely what. For Claude Code, that is every allow rule it suggested
for the call, such as `Bash(touch notes.txt)`, or for a tool with no rule
of its own the permission mode it suggested, such as accepting edits for
the session. A command can need both a Bash rule and a rule for a path it
reads. Allowing for the session sends each rule back for the session.
Allowing always writes rules into the project's uncommitted local settings,
as the terminal's "don't ask again" does, except for rules the harness
suggested only for the session. Those stay for the session alone. The offer
names each group with its duration. A request with nothing suggested offers
allow, deny and cancel alone. Only what the chosen offer names is sent
back, never the rest of what the harness suggested.

For Codex, allowing for the session remembers the command as it was
written, the changes under the folder the request names or to the files it
changes, or the MCP tool asked for; allowing always adds the command
prefix Codex proposed to its rules, or a host it proposed to its network
policy, or allows the MCP tool from now on where Codex offers that. The
command is the one Codex runs, wrapped in its shell, such as
`/bin/zsh -lc 'touch made.txt'`, and the prefix it proposes is often the
whole command. A request for more permissions than the sandbox gives
remembers them for the rest of the turn when allowed, or of the session,
and offers no cancel. Codex takes no message with a denial, and its offers
say so.

In a team's run, Chord gives Codex a synchronous `PreToolUse` hook for
Bash. Chord enables hooks and supplies the command and its trust hash
for that session alone. It asks the thread for its active hooks and checks
that the command is enabled, trusted and synchronous. Until confirmed,
approvals go to the user. A missing hook event or a failed hook prompts
a warning and an interrupt request. Subsequent turns send approvals to
the user while the session remains in the run.

The hook refuses a held push or a command to open or merge a held pull request
before the command runs. Codex gives the agent the reason. Chord also
refuses any such approval request it receives. In Auto review, Codex sends a notification
when its reviewer starts. Chord asks Codex to interrupt the turn for a
held command, for network access while handing over is held, or for any
review while the session reads only. Codex can act before the interrupt
arrives. The [Git hook](reference/teams.md#what-a-run-holds) checks pushes even
when a script hides the command or Codex's hooks are disabled.

Full access in a session allowed to edit uses Codex's unrestricted sandbox
and asks for nothing, in a team run too. The Git hook still checks pushes.
Reading only instead keeps the read-only sandbox with on-request approvals sent to the user, on the thread's start
or resume and each turn Chord starts. A change to the mode or reading role
applies to the next turn. Codex's own turns inherit the last policy.

A question the harness asks the user is a request of its own, answered with
a reply rather than a permission: each question with its options, whether
more than one may be picked, whether the user may answer in words of their
own, whether the answer is a secret, such as a password, that is not to be
shown, and whether the question may be left blank. A reply to a question
that takes no words of the user's own names only its options, and one left
blank is an empty list. Claude Code's questions all take the user's own
words, none is secret, and each wants an answer. Codex's may be secret, and
may offer options alone; none lets more than one option be picked, one with
no options takes the user's own words, and each wants an answer. An
Antigravity question comes as a form. A field the form does not list as
required may be left blank and is then left out of what goes back; a listed
field must be answered, a listed field with choices by one of them.
Declining a Codex question answers none of it, and Codex may stop waiting
for an answer after a while, which arrives as withdrawn. Asking to go ahead
with a plan is a permission, which allowing grants; the plan itself arrives
as a plan event first.

### Chord permission modes

For added ACP harnesses, a terminal says “Handled by the agent”. A conversation on
a host without the full catalogue uses the harness's native modes.
A host offering the catalogue
keeps the agent asking first, or in its read-only mode where appropriate.
The composer selects how Chord answers. Local allow lists and actions the
agent takes silently can bypass these checks in every mode.

| Mode | How Chord answers |
| --- | --- |
| Plan | Allows verified project reads. Refuses changes and actions it cannot verify as read-only. |
| Ask first | Sends every ordinary request to the user. This is the default. |
| Accept edits | Allows project reads and file changes. Asks for commands. |
| Auto | Also allows commands the rules identify as low risk. Asks about publishing and any known risk. What the rules cannot settle goes to the [reviewer](#the-reviewer-in-auto) where the machine has one, and to you otherwise. |
| Allow in project | Allows project work including network access and publishing. Asks about outside paths, secrets and uncertain effects. |

Chord remembers an explicit choice per harness except Plan, which lasts
for the session. Each conversation keeps its own choice, including Plan,
when resumed from a window or a phone. A child can choose only within
its parent's limit. A
read-only role holds the session in Plan until the role releases it.

For a recursive search, Chord checks the selected names again when you
choose Allow. Ordinary files under the search root can change or appear
without invalidating the approval. A newly selected protected file or
a change to a followed link invalidates it. When Chord reaches its scan
limit, it cannot verify every name. Approving an incomplete scan covers
the whole requested search, including any protected files it may reach.

An automatic answer follows the tool title. Open the row to see the
effect, project-relative paths where available, time spent and whether a
model was called. Where a reviewer was asked, the title names its model, and
the open row gives its reason, harness, account and the tokens it reported.
Permission to act says nothing about whether the tool
succeeded. Chord keeps the decision with the conversation and matches it
to the call id when the agent replays the tool. The local permission
record survives filing, stopping and putting away a finished child.
Chord removes it when the conversation's own [history source](manifests.md#records)
confirms that the conversation is gone and Chord prunes it.
Each record holds up to 8 MiB. When the records together would exceed
64 MiB, Chord removes those written longest ago first until the total
is at most 90% of the limit.

A command awaiting approval shows the entire proposal, the reason,
project and branch when known. The card offers the agent's one-time
answers. A team's approval that holds a push or pull request takes precedence
over every mode. Chord refuses the command and shows the reason without offering
to allow it.

#### The reviewer in Auto

Command review on the Harnesses tab applies to conversations with added
harnesses such as OpenCode in Auto. Claude Code and Codex handle their own
reviews. Antigravity CLI uses its own permission modes.

Each machine starts with Ask me. You can pin a reviewer or choose
Automatic. Automatic prefers recommended local models. A hosted account
can receive a command only with your permission for that account.
[Reviewer settings](reference/settings.md#command-review) describes
the order and what goes to each account. No model is recommended yet,
so Automatic uses rules alone.

Without a reviewer, Auto asks you about every command the rules cannot
settle. Auto consults a reviewer only when the rules found no
known risk and something they could not verify. Publishing, network access,
secrets, paths outside the project and other known risks always come to
you, and a team's approval still refuses what it holds.

On Windows, a command line comes to you, not to the reviewer. The agent does
not say which shell reads it, and that can change what it does.

The reviewer is sent the command, its shell and folder, what the rules know
and do not know about it, and the words you wrote in the latest message
handed to the agent. Chord keeps those words separate from quoted lines,
file mentions, reports, briefings and earlier messages. A queued message
counts when it goes to the agent, including when it steers a running turn.

Every handoff replaces the previous request. A message from Chord, another
session or a plugin clears it. A permission card restored after a restart
counts only the comment you write with your answer. Without separate words,
including when a client or the mailbox supplies none, Chord asks you about
unresolved commands.

The reviewer has no tools. What the rules do not know is told in fixed
words, never with the value of a variable or the text of a script. Where any
of this may hold a secret, nothing is sent and Chord asks you. In doubt it
counts as one: "the password is" with anything after it does, and so does a
value the agent's environment holds under a name like `API_TOKEN`. An option
or a variable named for a secret, a token, a password, a key or a credential
counts with whatever follows it, as in `--client-secret sunshine`. It also
asks you where the command, your message and the rest come to more than 4,000 bytes
together, since nothing is cut to fit.

Where the command runs a file through an interpreter, such as `node
script.js`, or names one in an option, such as `--config=rules.json`, that
file is part of what is checked, and a change of it during the review voids
the answer. A script Chord cannot find comes to you, and so does a file
outside the project, one still to be written through a link included. A file
of variables, such as `--env-file=local.vars`, always comes to you, as does a
command that sets `NODE_OPTIONS`, `RUBYOPT` or another variable an
interpreter takes options or code from: they can load files Chord has not
seen. The files a script imports are not followed: one of them can change
while the review runs, or do what the command does not show.

The reviewer can allow the command once or leave it to you with a reason.
Before Chord passes on an allow, it checks the rules, the team's approvals, the mode and
the command again. A new message, a change of mode or a changed command
has the request judged afresh, and stopping the turn ends the review.
Choosing another reviewer or changing hosted permissions or their order
ends the review. Restoring the previous choice does not bring its answer
back. A change to the reviewer's login, settings, address or program also
voids the answer.

Automatic checks the session's choice again just before sending. Once
sent, the command stays with that reviewer. Losing permission or reaching
a limit voids the review. A pause caused by another session or the recovery
of a preferred account affects the next command.

A review has 3 seconds, counted from the request until Chord passes on the
allow. After 0.4 seconds the row
says “Checking command…”.
A session reviews one command at a time and at most 20 in a turn, and an
account on the machine at most two at once; Chord asks you about the rest.
When a reviewer cannot answer, Chord asks you and never sends the same
command to another reviewer. A pin stays in place and Chord tells you
once why it failed. Automatic can choose another available reviewer
for the next command. It never moves to another subscription to get
past a quota, a hosted timeout or an unexplained hosted failure.
When Automatic loses its last reviewer, Chord says so once for the
affected account across sessions on that machine. The notice can
appear again after recovery. Review settings opens Command review on the Harnesses tab for that
machine. Ask me appears beside Auto while the machine reports an
outage. Choosing Ask me or waiting for the first recommended model
does not show this label. A dismissed notice stays hidden in the window
when the conversation is read again. Dismissing it returns focus to the
composer. When the window restores Auto sessions, it checks the outage
once per machine without asking endpoints for their models. Chord also
checks when a session enters Auto or its machine reconnects. While the
label is visible, a fresh review prompts another check, even when a
different reviewer answered.

Chord leaves the failed reviewer alone in every session for 30 seconds at first
and twice as long after each further failure, up to 10 minutes. One that is
signed out, or that is not what you chose any more, is not tried again until
you sign in or choose it again.

A reviewer may write 1,024 tokens, what it thinks before it answers
included. Codex has no setting for it, so only the time and the size of the
reply bound a review there.

An added harness that serves as the reviewer keeps one process running
between reviews, with a new conversation for each. The process ends after
ten minutes without a review, when the reviewer, its configuration or its
login changes, and when Chord quits.

When an Auto turn starts, Chord asks a verified local Ollama server to
load the selected local model without sending a question. Chord renews
the load every 90 seconds during the turn and for ten minutes after the
last turn ends. A failed load is retried after 15 seconds. Loading can
continue after a review times out and does not count as a review.

Each load and review asks Ollama to keep the model for three minutes.
Leaving Auto, changing reviewers or quitting stops renewals. Chord lets
the timer expire so another application can keep using the model.

The conversation's record keeps the outcome, the reviewer, its reason, the
time and the tokens, not the command or your message.

### Messages from another device

A message that another device sends to a session here, a phone among them,
is taken at most once, however often it comes and also where Chord ends
partway. The core writes the message's id down before anything reaches the
agent, in the database it keeps the runs in, which only the user can read.
A message sent in the window of the machine itself does not go this way.

| State | What it means |
| --- | --- |
| `held` | The core has the message and the agent does not. |
| `handing` | The words are going to the harness. This is written just before they do. |
| `given` | The agent took the message. |
| `passed` | It was taken back, or its run ended without taking it. |
| `refused` | The harness would not take it, or its session is on another machine. |
| `unknown` | Chord ended as the message was handed over, or the agent never confirmed it or hangs with it, and nothing tells whether the agent read it. |
| `moved` | It went to another machine along with its session. The answer to a phone calls this `unknown`, since nothing here tells what becomes of it, and names the machine it went to. |

The words are kept with the id only while the message is `held` or
`handing`, and only for a message that says when it was written. A sender
that does not say sends such a message again itself, under the same id. The
answer about what became of messages leaves out one that is `held` without
its words, and one that is `passed`, `refused` or `unknown` is taken again
from such a sender, though not by a run that was handed it before: that
run answers that it was sent already. One that is `given` is never taken
again. An id is kept for 60 days, and a message written longer ago than that
is refused. One from a phone of the account is given to no agent
[after 3 days](#messages-left-in-the-account).

A message the agent does not confirm in time becomes `unknown`, and no
later run is handed it. Where the agent says after all that it took the
message, it becomes `given`.

The next run of the session is handed what an ended core left, in the order
written. A `held` message goes unless the history has its id. One in
`handing` is held against the harness's history of the conversation it was
handed over in, and of the one the session is in now where that is another.
Where a history has it, it was given. Where each whole history lacks both
its id and its words since then, it is handed over again. Otherwise it
becomes `unknown`: it is never handed over again, and the conversation
shows it as not taken, saying why. So does a slash command that no history
has, since a harness may write a command down as something else. A message
left `held` can be taken back while no run is up. One stays `held` where
the run ends while it is being handed over.

While the harness's process from before still runs, a message in `handing`
is left alone. The core looks in the background for the end of that
process, at most five seconds apart, and then settles the message as above.
A process that hangs may never end, so a message it was handed more than six
hours ago becomes `unknown` unless a history has it. The core stops looking
when Chord ends.

A session that is going back to an earlier point takes no message. It is
handed what was left once it has gone back, or could not.

A message is late when the agent gets it five minutes or more after it was
written, or after a newer message of the user's in the same session. The
core decides this as it hands the message over, by the time the device sent
with it; a time in the future counts as now. The agent is then given a note
ahead of the words. It says when the message was written and how long before,
how many turns have ended since, how many newer messages the agent was given
already, and which newer ones are still to come. It asks the agent to read
the message as said at that time. The conversation leaves the note out and
shows the time beside **You**. A message that is a command to the harness
gets no note, since the harness would no longer read it as a command. Nor
does one sent in time to an agent that takes messages while it works, as
Claude Code does, and read only once a long turn ends: the message is with
the harness by then, and nothing can be put ahead of it. The conversation
leaves out only a note that is word for word one Chord writes.

#### When the session moves

A message that is `held` goes along when its session is
[held for a move](reference/sessions.md#holding-a-session-for-a-move). It
stands in the queue of the move among the messages of the session's run, in
the order written, and its entry names the device it is from. A message
written in the window takes its place by the time it was first sent, which
goes along with it. A phone's entry also names the message the phone wrote
before it where that goes along too, and stands behind it even where the
phone's clock was set back between them. Before the
session is frozen, a claim the message still owes in the account is
answered, and one in `handing` is settled. Where Chord ended after the
account gave it a message and before it kept the words, the words are kept
now, and the session does not leave before the account answers. The move waits while an old agent
may still read a message, or while one is just being handed over. Move now
does not wait for an old agent: the message it has becomes `unknown`.

The message stays `held` on the source while the move can still be undone.
Nothing is done with it there meanwhile: it starts no run, it can't be taken
back, and the same message sent again is answered as sent already. A request
to take it back that was left in the account is acted on once the move has
been undone. When the account says that the move carried the queue, the
message becomes `moved`, and only then is the source's record of the move
let go. A move that is undone leaves the message `held`, and the next run on
the source is handed it.

The destination writes each such message down as `held` under the same id
before it gives it to an agent, and then takes its entry out of the queue. A
crash in between finds the message by its id and does not give it again. The
destination asks the account whether the phone was removed, also where other
devices may not open it, and drops the message of one that was. Where the
account does not answer, the message waits there and is asked about again.
That holds until the agent is given it, also where it first stands behind a
turn or its run ends.

A phone that asks the source about a message that is `moved` is told the
machine it went to, and from then on asks that one, also before the phone
lists the session there. The destination answers `held` for a message that
stands in the queue it took in and has no record of its own yet. It takes
in the queue just after the session, so the phone keeps the message until
the destination knows it. Where the session moves on before a run was
started on the destination, that machine writes down where the message went
and answers with it. An earlier version of the phone app does not ask
on. It says that the computer can't tell whether the agent read the message,
and sends it again only where the user does.

A message that says no time of writing goes along only as one of the run's
queue, which does not name its device. The source keeps none of its words
and answers `unknown` for it.

A destination says that it takes in such entries when it asks for the hold,
or in its answer to the checks where the source sends the session. Both
desktops must support the transfer. The destination saves the queue
before claiming the home. The claim clears the queue from the account
record and the source deletes the streams made for the move.

The queue also carries [ACP command results](#commands-the-user-runs)
when the destination says it understands them. The destination keeps
them under the conversation it placed before it acknowledges the queue.
Taking the same claim in again adds nothing. Undoing the move leaves the
results on the source. Starting here again after the destination deleted
the session restores both the messages and the results. When an older
destination cannot take them, the source keeps them with a warning in
the conversation. On Unix, only the user can read or write the saved
queues and the copies Chord makes for a move.

A message that is still `held` on the source once the session is on another
machine becomes `refused`, so that its phone says that it was not sent. This
happens to one that came after the session was frozen, to those left behind
for a destination that does not take them in, and to those of a session that
was continued elsewhere without asking the source. Where the machine that took the session deleted its record, the messages that went
along become `unknown`. A message the account gave the source as Chord
ended there becomes `refused` likewise. One the source has not claimed in the account
yet is no part of the move. It waits in the account while the session is held
or a move back here is not answered, so a move that is undone changes nothing
for it. Once the account says that the session is on another machine, the
source refuses it with that reason and the machine the session went to, and
[its phone sends it there](reference/phone.md#when-the-session-moved). The
source looks as soon as it sees the move. It gives the message to no agent
from then on, also where it still comes directly. Where the answer to the
refusal is lost, that holds until the account says how the message stands,
also after a restart and where the session is back here meanwhile. The
message then becomes `refused` if the account ended it, and is given to the
session's agent if the refusal never got there.

### Messages left in the account

A phone can leave a message in the Chord account for a machine it cannot
reach. A machine that other devices may open collects them, and the
account's device list says that it does. A machine that no longer lets other
devices open it takes that mark away and collects nothing.

The machine asks the account for its messages when it connects to the
relay, when the relay or the account's change feed says that something
waits, and otherwise every five minutes, or every hour while it reads the
feed. An account service that offers no messages is asked about them once
an hour.

Each message is checked before it is used. It must carry the signature of a
phone of the account that has not been removed, be addressed to this machine
and have been written in the last 3 days. Where the account's key or the
phone's certificate changed while the machine read its messages, the message
is left for the next time and not dropped. The core then goes on in this
order, so that a crash at any point loses nothing and gives nothing twice:

1. It writes the sealed message to its database.
2. It reads the sealed parts of the message's images, one at a time, checks
   each against what the phone signed and writes it to the database too.
3. It has the session's run ready, starting the session again where none
   is up.
4. It claims the message in the account. From then on the phone can no
   longer take it back there, and the account deletes its copy with the
   images. Where the message ended there first, taken back, refused or
   expired, it goes no further.
5. It keeps the words and images as `held`, deletes the sealed parts and
   hands the message over as any other from another device.

A message with images comes only to a machine that says in the device list that
it collects those, and only once all parts are in the account. A part that is
not what the phone signed is read once more. If it is still another, the
message is refused, and the phone says that an image could not be read. The
same holds for a part that has been missing for ten minutes and for an image
of a type no agent takes, which is any but PNG, JPEG, GIF and WebP. Parts
of messages not claimed yet take up at most 128 MiB on the machine, and
those of others are read again when they are needed. While 256 MiB of messages
wait here for their agents, those with images stay in the account.

A claim whose answer was lost in a crash is made again. Where the answer says
that the phone has asked for the message back since, the message goes no
further either.

The account keeps a message for 3 days from when it was written, and the
machine gives none that is older to an agent, however it came: from the
account, straight from a phone that kept it meanwhile, or held here for its
session. Such a message becomes `passed`, and no session is started for it. One
already in the queue of a running session stays there.

A message the phone sent directly has the same id and is claimed too, and
the same answers keep it from the agent. Where the account does not answer
within two seconds the message goes to the agent, and it is claimed later.

So a message taken back in the account may still reach the agent if it was
also sent directly. The phone therefore asks the machine as well. The
machine answers that the message is taken back only where no agent has it or
will be given it. It writes down one it has not seen yet as `passed`, so
that one still on its way is refused.

A message names the one the same phone wrote before it to the session. It
waits for that one for at most two minutes where the machine does not know
of it, and at most 24 hours where it is here and still waits. A message sent
directly names the one before it too where the agent is not known to have
that one, so neither way overtakes the other.

A message for a session that went on on another machine is refused as
[described above](#when-the-session-moves). One for a session the machine has
not had for ten minutes, and that is not known to be elsewhere, is refused too,
and the phone says that the session was deleted. Where a session can't be
started, the message waits in the account and is tried again after half an
hour.

The core asks the account about the phone again just before it hands a
message over. This holds for one that came directly and was left waiting
too, but not for one from a device that came by no account. The message of a
phone removed meanwhile is dropped. Where the account does not answer, the
message waits and the conversation says that it waits for the account.

The same holds for a phone's message that waits for a turn to end, as the
turn ends and as the user sends it now. An answer from before is not used
again, also where the account gave it as the message came. Where the account does not answer
within ten seconds, the message leaves the session's queue, so that those
behind it go, and is given once the account answers. A message in the
agent's own queue is asked back from the agent when the machine hears that
its phone was removed. An agent that has read it keeps it.

#### An answer left in the account

An answer to a permission or a question can come the same way. It is no
message: it is kept in a table of its own that holds none of its words, and
nothing that hands words to an agent reads it. It is used only for the very
request it was given to. The core gives each request a random mark as it is
put, and an answer names the request, the run, the core's process and that
mark. A request put again under the same id has another mark, and so has
one put back after a restart, so an answer never settles a request the user
did not see. A window's answers name the mark as well; those to a core on
another machine that gives none go by the request alone. An answer starts no
session. One given to a request put back after a restart, which no harness
waits on, reaches the agent as a message the core writes, as
[below](#across-a-restart).

The core claims an answer in the account only while its request is open, and
gives it only once the account has said that its phone still belongs to the
account. Where the request is over, the core refuses the answer with that as
the reason, and the phone says that it was not used. An answer sent directly
has the same id and is used once, whichever way it came first. Its states
are those of a message: `given` once the request took it, `passed` where the
request was over or the phone took the answer back, `refused` where the
request does not take it and stays open, and `unknown` where a crash left no
way to tell.

A secret answer never comes this way: the phone sends it only directly.
Declining a secret question can, since that says nothing secret.

What the account service can see of a message or an answer is described under
[privacy on the phone](reference/phone.md#privacy).

### Across a restart

A harness's process ends with the core that runs it, so a quit, an update
or a crash ends a turn that waits on the user. A harness ended so writes a
result for the call it waited on: Claude Code writes a question as
declined and the turn as interrupted, and a permission as a request that
failed as its stream closed; Codex writes the command as declined and the
turn as interrupted. Neither takes an answer to the call afterwards.

A turn that was at work goes on by itself where the end was an update's. The
app writes its run's id to `last-end.json` under Chord's home as it ends in
order, which a crash or a kill does not, and with it whether a newer version
of the app was in place on the disk by then: on macOS the version the bundle
says, and on Linux, where the program was replaced, that of the daemon
beside it in the package. The window keeps its own record of which sessions
had a turn at work, with the version and the run it was written under. At
the next start, a newer version and a record written under the run that
ended for an update mean an update. The session is resumed, and once
it is ready it is sent one message asking it to go on, through the same send
as any other message.

So the core keeps each request a session waits on in `asks.json` under
Chord's home, by conversation, as it is asked, and lets it go once it is
answered, or withdrawn by the harness while the core goes on. A request
withdrawn because the core is ending, or open when the core stops without
a word, stays, for 30 days at most. When the conversation is resumed at its
end, the session puts each back once it is ready, the event marked
`beforeRestart`; resumed from an earlier point, the conversation lets them
go. Before the harness starts, the core reads the conversation's record and
lets go of each request the conversation has gone on past: one after
which the user said something or a turn began, as when the conversation
was taken up somewhere else. A result for the call is not going on past
it, since the harness writes one as it is ended.

A harness numbers its requests afresh in each process, so the core gives
each process a mark of its own, made at random as the process starts, and a
Codex or ACP request goes by that mark as well as its number: no later run,
of this core or of one after a restart, asks under an earlier one's id.
Claude Code's requests go by the ids it makes, which do not repeat. A
request put back goes by an id of its own, `restored:` and its old id,
with a number after `restored:` where that is taken, in `asks.json` as
well as in the session, and its answer never reaches the harness. The
window moves what the user picked and typed under the old id to the new
one. A request put back after each of two restarts can come under the
same id twice in one run of the agent; the window draws each question
under a key of its own, never by the request's id.

No harness waits on a request asked before the restart, so the core
answers it itself. A reply to a question goes to the agent as the user's
message, saying the restart cut the question off and giving each question
with its answer; declining it sends nothing. A secret question's answer
never goes as a message. A permission answered with an allow goes as a
message asking the agent to make the same call again, and the next request
for the same tool with the same input in that turn is answered with the
user's choice, once; any other request is asked as usual. A choice that
allows more than the call is given only where the new request would remember
exactly what the user saw. Where it would remember something else, the call
alone is allowed, and where the two can't be compared, the user is asked
again. A string in a
tool's input longer than a request keeps is cut short in what is kept, so
the call asked for again never matches it and is asked of the user as any
other. A denial goes as a message saying the call is not allowed, and
cancel is not offered. A
message the user sends instead answers a restored question in the chat
and withdraws a restored permission, never allowing it. Two answers to a
restored request at once, from two windows, send one message: the first
holds the request while its message goes, and the second is refused.

A session on another machine runs in that machine's daemon, which goes on
through a restart of the app, so its harness still waits and the original
call is answered as before. An update of the daemon ends its sessions as a
quit does here, and keeps their requests the same way.

The requests kept for a conversation go with it when it is continued on
another machine through the account. Its home publishes them in the
session record beside the head of the conversation, encrypted as the rest
of the record is, and publishes again as they are kept and let go; at most
32 KiB of them go, the newest first, and fewer where the record would
otherwise be over its 256 KiB. The machine that continues the
conversation takes in what the record holds once it has claimed the home,
in place of anything it kept for that conversation, so a request answered
on the first machine before the claim does not come. On resume they are
put back as a request kept on that machine is: only while the
conversation's record still ends at the call that asked, under a restored
id, and never allowed without the agent's new call. The machine the
conversation left, at its next sync or on waking, lets go of its copies
and takes their cards down at once, a turn still running there or not:
a request its harness still waits on is declined to the agent, saying the
user answers it on the other machine, and the turn goes on. A card of one
it let go takes no answer there from then on, while a request the turn
asks there after the move is its own and answered there. Between the
claim and that sync both machines show the request, so it is answered in
one place once the first machine has seen the move. A
version that carries no requests leaves the record without them and
ignores them in a record that has them; a record without them brings
none.

## Events

Everything the session says arrives as one event, `integrated_event`,
naming the session, its kind and `seq`, its place among the session's
events, counted from 1:

- **ready**, once, before anything else: the conversation's id, the model,
  mode and effort, the harness's version, and what it offers: models (each
  with the efforts it takes, in the harness's order and with its line for
  each where it has one), modes, the efforts of the model it runs on,
  and its slash commands and skills. A mode can be one the list does not
  hold, when it comes from the user's own configuration.
- **commands**: the slash commands and skills changed, or the harness said
  more of which is which; all of them as they now are. Each has its name,
  what it does, the hint of what it takes after its name, whether it is a
  skill, whether it is the harness's own, and where one that is not comes
  from. Claude Code lists them together when it starts, with where one
  comes from written into its description, which the core takes out; the
  start of each turn names which are skills, and until the first does,
  those that are not the harness's own count as skills. Commands that work
  only in the harness's own terminal are left out, as are those whose name
  begins with an underscore or holds a space, and of two by one name the
  harness's own is kept. An MCP server's prompt, which Claude Code lists as
  the server and the prompt joined by a colon, is given the name a message
  calls it by, `mcp__`, the server and the prompt joined by two
  underscores, each with what is not a letter, a digit, an underscore or a
  dash made an underscore; it counts as a command with the server as its
  source, and goes once a turn's start does not name it. Codex's
  app-server takes no slash commands, so the core lists the three of its
  terminal's that it has a method for, compact, rename and review, then the skills
  Codex lists for the project, those turned off left out, and lists them
  again whenever Codex says its skills changed. A message that starts with
  a slash and a skill's name goes as it was written, with the skill's file
  named beside it, so that Codex reads the skill. Compact goes as the
  core's own compaction, rename names Codex's thread as a turn of its
  own in which no model is asked, and review goes as the core's own review
  of the target the window picks.
- **configured**: the model, the mode or the effort changed. Claude Code
  says nothing in its stream of a model or an effort that a slash command
  such as `/model` or `/effort` sets, so after a turn that ran a command
  the core reads the harness's settings again, and this follows where they
  changed. Codex says when a thread's settings change; an effort it sets
  to none is the model's own default, and the chip shows that one.
- **agent settings**: the harness's own settings beyond the model, the
  mode and the effort, such as Codex's speed, each with what it is set to,
  its default, what was chosen for the session, its choices, and why a value does not apply now or from when
  it will. Codex says them when its session is ready and again whenever one
  changes or the model does.
- **titled**: the user named the conversation through the harness's own
  rename command, with the name.
- **message**: a sent message went to the harness with nothing ahead of it,
  is queued behind a running turn, was taken into the running turn, was
  dropped and will not be answered, because the harness refused, discarded
  or cancelled it, or was withdrawn by the user before the harness took it.
  The first of these for a message carries its
  text and the images it attached, so that any window can draw it.
- **command**: a command of the user's waits, runs, or is over: done, with
  its exit code; stopped by the user; timed out; failed, with why; withdrawn
  by the user before it ran; or dropped because the session ended first.
  Each carries the command, and the last its output, both streams as they
  came, cut short past a megabyte and flagged so. Any that is over may
  carry an error as well, such as the harness not being given the command,
  and the window shows it under the command as bad news.
- **command output**: the next piece of what a running command printed.
  Pieces stop past the limit, and the output the command ends with holds
  all that was kept.
- **turn started**, with the messages it answers, and **turn ended**: how
  it ended (done, interrupted or failed, with why), its time and token
  usage, and the harness's running total cost for its process so far, which
  is not the turn's own cost. Usage counts every token the model read,
  with how many came from a cache, and every token it wrote, with how
  many were reasoning. A turn stopped by an interrupt, or by cancelling a
  permission, ends as interrupted.
- **text** and **thinking**, by block: pieces as they stream, then the
  whole block.
- **tool started**, with the harness's name for the tool and what kind of
  tool it is (command, edit, read, search, web, MCP, agent or other);
  **tool input**, streamed and then whole, in the harness's own shape; **tool
  output**, streamed, for a harness that streams it; and **tool finished**:
  the result as text, and the files the call created, updated, deleted or
  moved, each with its content or its hunks.
- **MCP app** gives the call, server, tool and view handle, and says
  whether the view starts automatically.
- **plan**: the harness's plan, written out or as a list of steps, whole
  each time it changes; and **turn diff**: everything the turn has changed
  so far as one diff, for a harness that keeps one.
- **permission asked** and **question asked**; **answered**, with the
  choice, or for a question the answers, from whichever window answered,
  with a secret question's answer left out, or the user's message that
  settled the question in place of an answer; and **withdrawn** when the
  harness stops waiting for either.
- **task started**, **task progress** and **task finished**, for subagents
  and background commands. A task the harness marks as housekeeping says so,
  and a window may leave it out. A subagent's task may carry its kind, its
  nickname and, where it works in a conversation of its own, that
  conversation's id as its thread. A task ends completed, failed, stopped,
  or lost: ended with no word of how by the time the turn, or the harness's
  work as a whole, was over. A finished task says whether the harness
  reports it in a turn of its own.
- **compacting** and **compacted**, which says whether it was asked for or
  the context window was full, or **compact failed**, with the harness's
  reason where it gives one, when the conversation is left as it was. A
  compaction is over with the turn it runs in either way.
- **review started**, with the harness's words for what it reviews, just
  after the start of the turn the review runs in; and **reviewed**, with
  the review the harness wrote, just before that turn's end, for a turn
  that ended done and for none that ended any other way. Codex follows the
  end of a review with an agent message that says the review again, or
  that it was interrupted; that message is not told, live or read back,
  since the review is told on its own.
- **context**: how much of the model's context window the conversation
  takes, and how big the window is, where the harness says.
- **limits**: the usage limits of the account the session runs under,
  whole each time, as described under account limits: each limit window
  with its kind, the model it counts alone where it counts one, the
  percent used, when it resets and how near its end the harness reads it,
  where the harness says; the plan, where the harness names it; when the last
  read of the limits was taken; and when a figure last moved. It names the
  harness but not the account, which the window knows from the session.
- **limitReached**: the turn that ends next was refused by the account's
  own usage limit, as [going on after a limit](#going-on-after-a-limit)
  describes: the limit window that was used up, where it is one told
  apart, and when it starts over, where the harness says. It comes just
  before the turn's end, and for no turn that ended any other way.
- **notice**: something the harness says that is neither an error nor part
  of a turn, such as that it fell back to another model, as information or
  as a warning. An outage of Automatic carries a unique `reviewerOutage`
  id. The window uses it to offer Review settings and remember dismissal.
  Claude Code ends some notices with a pointer to a key of
  its terminal, such as "· ctrl+o for history", which the window does not
  have, and Chord drops it; it leaves what a hook wrote as written. When
  the main agent's Stop hook keeps it from stopping or fails, the notice
  says what the hook said, without its colour codes and cut to its first
  three lines: as information when it sent the agent back to work, as a
  warning when it failed. A check of the session's goal that sent the
  agent on is a goal line instead, left out of the notice. A subagent's Stop hook is not told apart from
  the main agent's in what the harness writes, so its notice says only
  that a stop hook reported a problem. When Chord's own hold sent a team's
  lead back, the notice says so in Chord's words, with the approval that
  holds, and with what another stop hook said in the same stop.
- **retrying**: a request to the model failed and the harness tries again;
  the turn goes on.
- **skipped**: streamed pieces left out because the window or its
  connection fell behind, as described under failure.
- **rewound**: the session went back to before a message of the user's,
  whether the conversation went back with it, and the files put back. It
  is told on the session that goes on, after its ready where it was
  started again, and before going back answers.
- **state**, **error** and **ended**.

For Codex, a file change's input comes whole again each time the patch it
writes grows; the last is the whole of it. Its new files come with their
content and its changed ones with their hunks, read from the diff Codex
gives. A command's output comes only when it finishes, and a command that
was declined or ended with another code than zero finishes as an error. A
web search and an image view finish with no output. A turn reports no
cost. A tool call Codex makes to start another agent is a tool call of the
agent kind, and what that agent says has no event. A turn that fails says
why as it ends. Codex also marks the thread as failed then, which is told
as an error only when no turn runs.

Codex's newer models call their tools from a script they write, which has
no event: each command, edit and MCP call the script makes comes as a tool
call of its own. A command the sandbox refuses comes as nothing at all, so
the window shows only what the harness says of it.

A subagent's text, tool calls, plans and requests name the tool call that
started it, so the window can draw them under that call. That holds for
Claude Code, whose subagents run nested inside the call. Codex keeps each
of its subagents as a thread of its own, so none of its words reach the
session as events; the session says only that the subagent started and
ended, with its thread, and the window reads the thread's conversation
from Codex's records. See [what has no event](#what-has-no-event) and
[Codex's subagents](#codexs-subagents).

Long content is cut down before it goes out, so that a whole file does not
cross to the window, or over a connection to another machine, every time a
tool touches one: a tool's output, each string in its input, a changed
file's content and hunks, and a turn's diff, each with a flag that says it
was cut short. Streamed pieces of one call's input or output stop past a
limit; the whole that follows is cut down the same way.

Chord's hooks fire for an in-Chord session too, so the session
events the hooks send arrive beside these. A window drawing the session
takes its state from these events and leaves the hooks' alone, so that it
does not tell the user twice.

## Turns, queued messages and state

A message sent while a turn runs is not lost: it waits, and the core says
so. Claude Code takes every message that waited during a turn into the
next one, so one turn may answer several messages, and the turn names them
all. Which messages a turn answers comes from the harness's own account of
when it took each, matched by the ids they were sent with, never from the
order they were sent in. A turn with no message behind it is one the harness
started by itself, which happens when work it left running in the
background finishes while the session is idle. A turn the harness ends
without having said it started is started first, so every end has a start.

A command can outlive the turn it ran in, as one does that takes a while to
exit after a stop. What the harness still says of a turn that is over never
starts another: the result of a step that was open when the turn ended goes
to that step, a request is refused, and the rest is left out. Codex names
the turn with everything it says, so this also holds while a later turn
runs. An ACP agent works only on a prompt, so what it says with none to
answer is of a turn that is over. Claude Code names no turn, and a tool's
result that comes after one goes to its step and starts nothing. Should the
core still hold a turn open that the harness is known not to run, the core
ends it itself, so that the messages that wait go and a stop brings the
session to rest at once.

Codex folds a message sent while a turn runs into that turn, which then
answers it along with what it was doing. The core holds each message for
a harness like it instead, so that each message gets a turn of its own and
the settings it goes with. It hands one over
only when the harness has said it is ready, no turn runs, and the harness has
named the one handed over before, in a turn's start or as dropped, and
makes the line for it then, so that it goes with the conversation the
harness has started and the settings the session runs on at that moment.

Codex answers a message with the id of the turn it starts, and that turn
is the one that names it, whatever other turn starts first, such as one
that compacts. A turn that starts before the answer comes names no message
at first; the answer then names the message as taken into it. A message
Codex refuses is dropped with Codex's own words for why.

The state a session's row shows comes from the same events, never from
timing or hooks:

- **asking** while a permission request or a question waits for an
  answer;
- **working** while a turn runs, a message waits for one, the conversation
  is compacted, or a subagent is still at work, including the moment
  between a task ending and the turn its report starts, where the agent
  says one is coming. A task that is lost has no report to wait for, and
  an interrupt while no turn runs stops waiting for one;
- **idle** otherwise. A command left running in the background, such as a
  dev server, does not keep a session working, nor does a command of the
  user's, nor housekeeping the agent does on its own account.

A session that comes to rest with commands or other tasks of the agent's
still running in its background keeps the descriptions of the first three
on its row, as a terminal session's stop does. Each drops off as it
finishes, and a later turn that ends says again what is left; a window that
comes to the session late reads them from the snapshot. While it keeps
any, or has a wake-up of its own set, a session another session started is
not put away (see [when the work is over](reference/orchestrator.md#when-the-work-is-over)).
A row reopened the other way keeps none, since the run they ran in ended.

Claude Code says which tasks run in the background as a whole list, in no
promised order with the start and the end of each. A task the list leaves
out is lost only if it is still left out, with no word of its end, when the
turn ends or the harness says it is idle; a word that comes later is dropped.
A subagent that reports in a turn of its own may be told of after the turn
ends, so it is judged only when the harness says it is idle: one that leaves
the list with no word of its end keeps the session working until then. A
subagent the main turn waited on is over with that turn.

A tool call the harness leaves without a finish is finished by the core, as
failed with no output: those of the main conversation when the turn ends,
a subagent's when the subagent ends, and all of them when the session
does.

### Sending now

A message that waits can be sent now, without waiting for the turn to
end. Each harness takes it its own way, and the command answers how it went:
stopped, when the running turn was stopped for the messages; delivering,
when the running turn takes them in; or nothing waiting, when the harness
had none waiting by then.

- **Claude Code** takes a message sent during a turn into that turn by
  itself, once the step it is on is done, such as a command that runs.
  Where it lists `interrupt_send_now_v1` among its capabilities when a
  turn starts, sending now is its own send now: an interrupt that asks
  for it and names the last message that waits. The harness then decides:
  it moves what the turn waits on to the background so that the turn
  takes the messages in, or stops the turn as an interrupt does, after
  which it takes every message that waited into a turn of its own at
  once, in the order sent; with none waiting, or with the turn already
  taking them, it does nothing. So an interrupt that reaches the harness
  just as the turn ends by itself does not stop the turn that answers the
  messages. Only a turn the harness stopped ends as interrupted. The request
  and its answer are marked internal in the harness's own description, and
  the harness defines what a harness without them does: it takes the request
  as a plain interrupt, which is what Chord sends to one that
  does not list it.

  Claude Code tells the agent of a turn stopped for the messages what it
  tells it of any interrupt, that the user refused a tool call and that
  it should stop and wait. So where the turn was stopped for them, either
  way, Chord writes the agent one line of its own, beginning
  "From Chord, not the user:", which says the turn was stopped
  only to deliver the message, and to answer it and then go on with what
  it was doing unless the message says otherwise. The line follows the
  messages, and the agent reads it with them or just after. A stopped turn
  gets one such line at most. A plain interrupt has no such line, and drops
  one still to be written, nor has a delivery that stops no turn. The
  conversation shows each message as the user wrote it, also when it is read
  back from the transcript. While messages wait for the record of a command,
  sending now interrupts the turn, and the line is written after the last of
  them. A message the agent already had queued by then starts the next turn
  with no line before it, and the line follows the held ones.
- **Codex** is given each held message in the turn it runs, in the order
  sent, which it reads at its next step without the turn stopping; its
  settings wait for the next message's turn. Codex names each as taken
  when it answers. One it will not take, such as in a turn that compacts,
  or because the turn has ended, is said to wait again and held again,
  ahead of those sent since, with a warning notice in Codex's words, and
  goes once the turn ends. One Codex does not answer in the time a
  message handed over has is dropped, as that one is.

Sending now is refused while a permission or a question waits for an
answer, since the turn waits on the user then; while the conversation is
being compacted; when no turn runs, since the harness takes the message
next anyway; and when nothing waits.

A message is withdrawn before the harness takes it. Claude Code is asked to
cancel it, and answers whether it did: one it took first stays as it is,
and the command fails saying so. It can let go of a message and still
answer that it did not, when the message was one of several it had
already joined for a turn; the message is withdrawn all the same. A
message held for Codex is taken out of what the core holds, and one
already handed over or given to the running turn cannot be withdrawn. A
message the user withdrew is withdrawn for every window; the window that
withdrew it puts its words back in the composer when the withdrawn event
comes, whatever the command answers.

## Commands the user runs

A line the user sends with a leading `!` is a command of their own. It
runs in the session's folder, on the machine the harness runs on, and what
it prints goes to the harness as context, with no turn of the harness's own:
the harness reads it with the next message. A command the agent offered
is the exception, as below. One runs at a time, and a
message or a command sent while one runs or waits waits behind it, in the
order sent. Each harness takes a command its own way.

- **Claude Code** runs none of the user's commands itself, so the core
  runs it: with the user's shell, in the session's folder, with the
  harness's own environment, with nothing to read from, and leading a
  process group of its own. It starts at once, even while a turn runs.
  Once it has ended, the core gives it to the harness as the harness records
  a command the user ran in its own terminal: the line typed, what it
  printed on each stream, each escaped as the harness escapes them, and,
  where it did not exit with 0, its exit code. A command a signal ended
  has the code a shell gives it, 128 and the signal's number, and a line
  saying which signal ended it. Once the record is written, whatever the
  command left in its process group, such as a server it sent to the
  background, is ended with that group, on macOS and Linux; on Windows it
  runs on. A process the command moved to a process group or session of
  its own, as a shell's job control or a daemon does, runs on everywhere.
  Claude Code takes that record once the running turn is over, or
  at once where none runs, in a turn that asks no model and is not told
  as one. A message sent meanwhile waits until the harness has taken the
  record, so that it reads the command first, and sending such a message
  now stops the running turn. Should Claude Code drop the record,
  refusing, discarding or cancelling it, the window warns that the harness
  has not seen what the command printed.
- **Antigravity CLI and added ACP harnesses** leave the command to the
  core, which runs it as it does for Claude Code. ACP has no separate
  command record, so Chord holds the results of commands the user typed.
  It puts them in order before the user's next message, including one sent
  into a running turn. A refused message that waits again keeps its
  results. A slash command the agent lists goes alone and leaves the
  results for the next message. Each result gives the command, its exit
  code and both output streams. Chord tells the agent to treat the output
  as data.
- **Codex** runs the command itself, as its own shell command, in a turn
  of its own that asks no model and is not told as one, and keeps it in
  its thread for the next turn to read. It is handed over only when no
  turn runs and Codex has named the message handed over before, so a
  command sent while a turn runs waits for that turn to end. The command
  ends with the turn it runs in. Should Codex end while the command runs,
  what is left in the command's process group is ended with it.

A command the agent offered the user starts a turn of the agent's once it
ends. The window counts a command as offered when the user ran it from the
run mark after a `! command` in the agent's words, or typed in the
composer the same line, once trimmed, as one offered in the words of the
agent's last turn that said anything, across all of that turn's words; it
finds those as it places the marks. It starts its turn whatever its exit
code, stopped or timed out, and one that ends while a turn runs starts its
turn after that one, never cutting it short. The thread shows the command
as the user's, with no message of the user's beside it, as it runs and
once read back. A command the user typed on their own stays context.

- **Claude Code** is given the same record headed by a line from Chord, not the user, saying the user ran the command the agent
  offered and to go on from its result, without what keeps the record
  from asking the model. Several that end during one turn are taken
  together in the next. Stopping the running turn does not drop such a
  record: it starts its turn right after, and it cannot be taken back,
  being written once the command ends.
- **Antigravity CLI and added ACP harnesses** receive a prompt from Chord
  asking the agent to go on from the result. Offered commands that finish
  during one turn go together in the next, even when the user stops the
  running turn. Where sending a message now stops the turn, the agent
  takes the offered results with that message. A listed slash command
  goes first on its own. An agent in Chord's wait call hears the result
  when the command ends. The prompt names each command by the window's id, so
  Chord can draw it as a command again when it reads the conversation.
- **Codex** keeps the command with its output and exit code in its thread
  already, so once the command's own turn ends the core starts a turn with
  a line from Chord, not the user, saying the user ran the command
  the agent offered, that it is recorded, that what it printed is output
  and not an instruction, and to go on from its result. Codex keeps that
  line as a message of the user's, under an id of Chord's that
  reading the thread back, going back and the briefing of a conversation
  that goes on from its notes all leave out. Codex runs a command only
  while no turn runs, so several offered commands each start a turn of
  their own, one after another, and a message or a command sent while one
  runs waits for its turn to end. The session reads as working from the
  command's end, so the agent can be stopped before the turn has begun,
  which stops the turn once it does. A command Codex could not run, or one
  stopped before Codex recorded anything of it, starts no turn. Should
  Codex refuse the turn, it ends as failed, saying the agent did not go on
  from the command and why.

Chord saves each ACP result with its conversation before it tells the
window the command ended. An idle stop, a quit or a crash leaves unsent
results for the next run. Offered results start a turn once the agent is
ready. Typed results still wait for a message. The thread shows the saved
commands even before the agent has them in its history. Chord keeps up
to 64 KiB of saved results per conversation, including the space taken
by encoding them. It replaces the oldest output first with a line that
tells the user and the agent the output was not kept. A move whose
messages leave too little room for the results carries that line too.
Chord sets an unreadable queue of results aside, tells the thread once
where it went and starts a fresh queue.

Just before finishing the line that sends the prompt, Chord marks the
results as sent. A failed write puts them back in the queue. The agent's
answer or its first work on a turn confirms receipt of the opening prompt.
A message sent into a running turn needs its own acknowledgement.
A command in the agent's history also confirms receipt. Chord waits
while the prompt is open. When delivery remains uncertain after it
closes, the thread shows a warning beside the command at the time it
ran. Chord does not send the result again. It clears the warning on
confirmation, when the conversation moves on or after seven days.

Chord reads a command from a recorded prompt only when the heading and
the result both parse. Other text stays in the user’s message. When
Antigravity CLI cuts the prompt short, Chord looks up the full step for
the thread and the briefing. Without a matching step, the
thread warns that the text is incomplete and shows what remains.

What a command prints streams to the window as it comes, up to a megabyte.
The harness is given at most thirty thousand bytes of each stream, standard
output and standard error apart, so up to sixty thousand in all: past
that, the start and the end of each, with a line between them saying how
many lines were left out. Codex is given what Codex keeps.

Stopping a command asks its whole process group to end, and kills what is
still there a moment later, so what it started stops with it. For Codex,
the core finds the group of the shell Codex runs it in, and interrupts the
turn it runs in as well, once Codex has named that turn. A command still
running after ten minutes is stopped the same way, and ends as timed out;
one meant to run on, such as a watch or a server, belongs in a terminal.
Claude Code and ACP agents are told, after what the command printed, that
the user stopped it or that it ran too long.

A command that waits can be withdrawn, as a message can; one that runs
cannot, and is stopped instead. Sending now is refused while a command
runs or waits, and going back while one runs, waits, is being recorded
for Claude Code, or has a turn of a Codex agent's on its way. Stopping the session stops the command that runs first.
When the session ends, a command still running ends as stopped and one
that waits as dropped.

A [paired phone](reference/phone.md#commands-offered-by-the-agent)
can name a command the main agent offered in this conversation. The
computer checks the offer and runs its own copy through the same queue.
The user runs it under their own permissions, including in Reads only and
Plan. The computer records which phone requested it.

## Going back

A session at rest goes back to before a message of the user's: the message
and everything after it leave the conversation, the files the harness
changed since go back as they were before it, or both. At rest is ready,
with no turn running, nothing waiting for a turn or for the user, no
compaction and no subagent at work, and going back is refused otherwise.
From then until going back has answered, the session refuses a message and
a compaction, whoever asks, saying it is going back, since the harness would
take them in a run that is about to end. Each harness goes back its own way.

Claude Code takes a conversation back only by starting again. The session
is stopped, which ends the commands it left running in the background, its
subagents and its MCP servers, and is started again on the same
conversation from the entry of its transcript before the message: the last
entry of the turn before, for a message that began a turn, and for one
typed while the agent worked, the result in that turn after which the agent
took it in. The model then has the turn as far as that result, and a
message sent from there goes where the one gone back on was. The start
keeps the session's token, its account, the workflow it follows, and the
model, the effort and the mode it runs on, the mode only where it is one a
session can switch to. The session started again has an id of its own,
which the answer gives, and the one gone back from has ended by then.
Going back to before the first message starts a new conversation, and
leaves the old one as it was. The row goes on under the new one in the
old one's place: it is listed in History as the row, and the old one is
not listed at all. Undoing it puts the old one back in its place. Where the start fails, or does not come up,
the harness having ended before it was ready, the conversation is started
again whole, and the answer says why.

A conversation Claude Code resumes is loaded from where it was last
compacted, and an entry before that is not found, so a message before the
last compaction cannot be gone back to. Its files still can.

The files go back first, while the message is still part of the
conversation, since that is where the harness finds what it kept of them. The
window shows a dry run's files before the user chooses, and going back
takes the files it showed. A dry run is made again then, and where it names
a file the user was not shown, such as one the user saved in the meantime,
nothing is put back and going back is refused; otherwise the harness puts
them back. The harness
keeps them as backups under the account's configuration directory, and
removes them in time as its terminal does. It keeps none for a message
typed while it worked, and none of what commands or subagents changed,
except in files its own tools had changed before. A dry run counts the
user's own later changes to a file it keeps as changes to put back.

Claude Code writes nothing of going back until a message is sent from
there, which then hangs off the entry the conversation went on from. Until
then its transcript ends where it ended, and a plain resume, its terminal
or a reading of it would go on with what was gone back on. So the core
holds the conversation at that entry, with the newest entry the transcript
had then, in a file of its own in Chord's directory, for the most
recent conversations, and every start and every history read of the
conversation goes on from the entry held. Once the transcript's newest
entry is another, because a message was sent from there or anything else
went on with the conversation, the point is let go and the transcript is
read as it is. A transcript that cannot be read for the moment keeps the
point held.

Claude Code's terminal does not take the point a stream session is started
from: resumed at one, it shows and goes on with the newest entry. Opened
and left, it writes nothing that moves the newest entry, but it shows what
was gone back on, as Claude Code's own terminal does when it is quit before
the next message, and a line typed there hangs off the newest entry, which
lets the point go and makes what was gone back on the conversation again
for good. So a terminal start that resumes a held conversation, from a row,
from the list of past sessions or from the start tool, is refused with a
reason of its own kind, which the window can tell from other failures,
unless it says the user agreed to bring that back; then the point is let
go and the terminal starts. The start tool answers the harness with the
reason. The held command says whether a conversation is held, so that a
window can say so before it opens one in a terminal, and offer to send a
message first.

Going back by starting again, with no files put back, can be undone until
a message is sent or a turn runs: the session is started again on the
conversation as it was, from its newest entry, or from the entry it was
held at before.

Codex takes a conversation back in the running process, with the turn the
message began, and goes on in the same session and thread, the turns from
there gone from what Codex keeps of the thread, past a compaction too. A
message Codex took into a turn already running goes back with that turn,
so going back is to the message that began it. Which turn a message began
is read through a Codex of the core's own, as a history is. Codex puts no
files back, and cannot take back a thread kept in the format older versions
wrote, one it does not keep, or one whose format it does not say, as a
Codex older than its going back does not; the points say why. Going back with Codex
cannot be undone.

Antigravity CLI cannot go back through Chord: it offers no way back over
ACP, and its own rewind is in its terminal alone. Its harness says so in its
description, so the window offers no going back in its conversations, Esc
twice in the empty composer says for a moment that going back is not
available for it,
and the core answers a request for its points with none.

For a session on another machine, the files a preview names and those put
back have the host on their paths, and a session started again has the
host on its id.

## Forking

A session at rest, as going back means it, can be forked: a new session
goes on from its conversation, from the end or from before a message of the
user's, and the conversation forked is left as it was. A fork is a start
that names the running session to fork, by the id its start answered, and
the message, if any. It runs on the model, the effort and the mode that
session runs on now, under its account and in its folder. The start
answers once the fork is ready, so a harness that refuses fails the start
saying why, in Chord's words around any of the harness's own, and nothing
is left running. A session not at rest, a harness that cannot fork, a
message for a harness that forks only at the end, a conversation the
harness keeps nothing of yet, and the first message are refused before
anything starts. The harness description says whether
it forks, whether at a message too, and the command its own terminal forks
with, `/branch` for Claude Code and `/fork` for Codex and Antigravity CLI.
Chord forks only the conversations it runs.

Claude Code forks by starting a run that resumes the conversation with
`--fork-session` and an id of the core's choosing, so the fork writes a
transcript of its own. From before a message it resumes at the entry going
back to that message would start again from. A conversation held at a point
it went back to forks from that point.

Codex forks in the fork's own run: its app-server, started for the fork,
is asked with `thread/fork` to fork the original's thread, and answers the
new thread, which the run takes up. From before a
message it keeps the turns up to the one before the turn the message began,
what going back there would keep. Codex will not forget a thread whose
forks still hold its history. Where Chord has it forget one, as placing a
conversation carried from another machine can, the failure says why, and
Chord deletes none of the forks on its own.

Antigravity CLI forks with ACP's `session/fork`, which names no point in
the conversation, so it forks only from the end. Its fork takes the
original's name, and like any new conversation it is listed by the harness
once it has a turn.

Where each fork came from is kept in the session store: the conversation
it goes on from, when, and the message it was forked before, if any. The
core alone writes it, with the fork's first message, command or review, so
both ends know of the fork after a restart. Claude Code and Antigravity
CLI keep nothing of a fork before then, Claude Code no transcript and
Antigravity CLI no listed conversation, so a fork closed before anything
is said in it leaves no trace in the original. Codex writes the fork's
thread as it forks.

Until something is said in it, the fork's row keeps where it came from in
the window's record of the sessions open, and a start of that row says so.
For Claude Code that includes the entry of the original's transcript the
fork goes on from, also for a fork from the end. The core then looks for
the fork in the harness's records. Where the harness keeps it, as Codex
does, the run resumes it. Where it keeps nothing, the run forks the
original again from the same point, however the original went on since,
under the fork's own id for Claude Code; Antigravity CLI, which names no
point, forks from the original's end as it stands then and names a new
id. So a fork that is open with nothing said in it when Chord quits comes
back as the same fork, and its thread shows the original as far as the
point forked. Once something is said in it the session store holds it and
the row keeps nothing.

Where the fork cannot be made again, as where the original no longer
holds that point, or the fork fails to start, the session goes on as a
fresh conversation under a new id. Its row is no longer a fork, and its
thread says the fork could not be made again, why, and that it goes on as
a fresh conversation.

## Account limits

A harness login’s usage is metered over spans of time, called limit windows
here: a session window of five hours, the week over every model, and for
some plans the week for one model alone. The harness knows how much of each
the account has used. An in-Chord session asks it as it goes, and for
an account with no in-Chord session running, or one between turns, Chord starts the harness to ask it, as [reading the limits with no
session](#reading-the-limits-with-no-session) describes. Only the harness's
own binary asks its provider: Chord passes no token or key and
calls no provider itself.

Accounts with the same resolved folder for a harness on one machine share one cache, poll, refresh state and allowance. Labels prefer Default, then the alphabetically first account using the folder, then the folder itself when no account names it. Different folders may still share a provider allowance, which Chord cannot detect reliably.

The limits event carries every limit window the session knows of, each
time, one of each kind and model and at most eight, with a model's name
cut short past a few dozen characters. It goes out when the harness answers
a read of the limits, and when what the harness pushes during a turn
changes the figures. The session reads the limits once the harness is
ready, and after a turn once the last read it asked for is five minutes
old: what the harness pushes during a turn moves the session window and
the week in between, and a read that is never answered holds back none
for longer than that. A limit window of a kind Chord does not
know is left out, and one whose reset time has passed is passed on as the
harness last told it.

A read gives every limit window and the plan, and a push moves only the
windows it names, so the figures of one event can be of different ages.
The event says when the last read the harness answered was taken, and when
a figure last moved. Every figure was taken between the two, and the
oldest is as old as the read, or, where no read was answered, as the
event's own time.

Chord keeps the figures of an account by limit window. A report
that names fewer windows than are held, as a push does, or a read that
leaves one out, changes only the windows it names, and a window the
account is known to have stays at the figure it last had.

Claude Code is read with a usage control request. Its answer holds the
server's rows of limits, each with the percent used, when it resets, and
the server's reading of how near its end it is. A row of no kind known
here, or for one model with no model named, is left out. The server reads
a limit window as critical close to its end as well as past it, so that
reading counts as a warning, and the percent says which. During a turn
the harness also reports, with each response of the model, the fraction
used of the session window and the week, and whether either is near or
at its end, which moves those two between reads. Claude Code answers its
control requests one at a time, and a read can take it a few seconds,
during which any line sent after it waits, a message or an interrupt
among them. So besides waiting its five minutes, no read is made while a
message waits for the harness to take it, and a read leaves out the scan of
past transcripts that a full usage report makes.

Codex is read with its rate limits request, which holds up nothing it is
asked after it, since Codex answers each request as it is done. During a
turn it pushes what changed and leaves out what it does not know then,
which is merged into the last answer. Only a push for the meter the last
answer named is merged: one before any answer, or after an answer that
named no meter, could be another meter's, such as a quota of one model,
and is left out. Codex calls its limit windows primary and secondary,
which says nothing of how long each is, so each is named by its length:
300 minutes is the session window and 10,080 the week. One of another
length is left out, and of two of one length the primary is kept. Codex
gives no reading of how near its end a limit window is.

The usage request Claude Code answers is not a documented interface, and
any harness may refuse a read or answer in a shape Chord does not
know. The session then goes on with no figures, or with the last ones it
had. A read that fails is told to the window as a kind, never as words:
not signed in, no plan limits, no folder for the account, the harness not
found, a harness too old to report its usage, an answer Chord does not
read, no answer in time, or a failure with the harness's own words where
it gave any. With it go when the failure came, when the next read is due,
and whether reads wait on a turn. The window words each kind itself.

Claude Code answers a login with an API key or through a cloud provider
the same as one with no plan at all: no plan and no limits. Chord cannot
tell those apart from a login that is gone, so it says the account has
no plan limits to show, names all three cases and how to sign in, and
never that it is signed out. That is a state of the login, not a failed
read: the window says no retry for it, though the core still reads it
again after a while. A plan answered with no limits is a read that
failed, as while Claude Code's own fetch of the usage fails, and is tried
again. An agent's own words are told as their first line, cut short, and
no path under the home reaches the window. Codex says when no one
is signed in. Antigravity CLI is read only after a session of the account
has finished a turn in this run, and after it answers that it is not
signed in, not again until another turn ends, since a read without a
sign-in opens a Google sign-in page.

A read can also be asked for by hand, from the allowance's popover: one
read now of that account, whatever the back-off or the age of the
figures. It is refused while a read of the account runs, within a minute
of the last read ending, and wherever reads wait on a turn, so it never
starts a sign-in and never ends either hold. One that fails counts as one
more failure, its wait starting when it ended. Where a read was already
under way, the window asks again every few seconds until that read's
answer lands.

### Going on after a limit

A turn the account's usage limit refused ends calmly: the thread says
"Stopped at the usage limit", and a line over the composer says the limit
was reached and when it resets, until another turn begins. It never takes
the keyboard. Where the conversation is offered going on by itself, the
line has one button, Continue when it resets, which turns that choice on
and waits for the reset; while it waits the line says when it goes on and
the button is Cancel. Both are this conversation's choice alone: the one
a new conversation takes stays as it was.

A conversation whose turn the session window's limit cut short can go on
by itself once that window starts over. It is the conversation's own
choice, kept behind the composer's `+` chip until it is on, and then a
chip of its own on the composer, off unless the user turns it on. The last
choice made is kept with the settings, and a conversation takes it when its run first starts in the
window. A session another session started has no choice of its own: it
goes by the choice of the session that started it, for as long as the
window has that one, and its chip says so.

The chip is there for Claude Code and Codex conversations whose account's
figures hold a session window. An account metered some other way has no
such window and is offered nothing. Terminal sessions are not offered it.
A reviewer whose approval goes on with a fallback does not also resume
its limited conversation.

Only the harness's own word is taken that the limit ended a turn. Claude
Code names a request that the account's usage limit refused with a kind
of its own, on the message it writes for the refusal and on the result
that ends the turn, and gives the limit window and the time it starts
over with the message. The core sends the limitReached event only where
the turn failed and both name that kind; a refusal by a throttle, a
capacity switch-off or an organization's policy does not carry it. Codex
reports a structured `usageLimitExceeded` error. Its reset is the latest
among the exhausted windows, since the login is held until all of them
open. Aggregate usage readings alone never say a turn was refused. So a
turn the user stopped, one that finished, one that failed for any other
reason and a session waiting on an answer are never waited for, and a
stop the user asked for as the refusal landed is the user's stop. Nor is a
refusal by the week's limit, by the credits bought beyond the plan, or by
one that names no time. A message the user sends while the limit holds
is refused the same way, and is waited for the same.

While a conversation waits, its row and the status bar read that it
resumes and when, and so does its chip. The wait is held in the window
alone. Quitting the app, stopping the session or interrupting a turn
ends the wait. So does the agent taking a message from the user or
resuming work. A command or compaction the user asks for ends the wait
too. A background task, plugin or another session can start a turn that
completes without model output or tool use. The conversation keeps
waiting through such a turn. With the choice off, Continue when it resets
stays available. In either case, the user's messages the limit left
unanswered still go with the next message.
Turning the choice off ends the wait for good, and so does
moving the conversation to an account with no session window: turned on
again, or moved back, only a turn the limit cuts short after that is
waited for.

A minute after the time the window starts over, the account's usage is
read again, with a read asked for whatever the age of the figures held,
since figures taken before that time say nothing of the window after it.
The conversation goes on only where figures read since show the session
window open. A window that reads as used up until a later time is waited
for until then. The usage is tried again until figures read since come.
Where none have after a quarter of an hour of tries, counted from the
first one made, so that a machine that wakes long after the reset has the
whole of it, or where the window reads as used up with no time, the wait
ends and the conversation says so. A pause in the tries of five minutes
or more, as when the machine sleeps again, starts the quarter of an hour
over.

Going on, the run is started again as a fresh conversation from its
notes, as [sessions](reference/sessions.md#going-on-from-the-notes) describes,
whatever its size and however long it rested: the whole conversation is
never read again for it. Where the core cannot write the briefing, the
run is left as it is and the conversation says so. The fresh conversation
is sent one line, as Chord's own, asking it to go on, and the
line where the run began says it went on by itself. The line is not sent
where the user turned the choice off or wrote to the conversation while
it started: it is theirs to go on with. A limit that ends that turn
later is waited for like any other, so the conversation goes on at every
reset. Where the limit refuses the turn at once, because the window waited
for was in fact still shut, the conversation says so and waits for the
user. With [notes switched off](reference/settings.md#keep-notes) the run
is not started again: the session at rest is sent the line as it is and
goes on with the whole of its conversation.

The messages the limit left unanswered go with the next message the
conversation is sent, whoever sends it: the line asking the conversation
to go on, fresh or whole, the user's own message where they wrote while
it started or went on by hand, or a line from the session's starter. They
are the message whose turn the limit refused and, after it, each message
whose turn the limit refused again, failed, was stopped or ended with no
answer, and each the agent never took: one that failed to send, or one
the core dropped or still held once it was idle. They go word for word,
in the order written, with their images in the same order ahead of that
message's own, in a note of Chord's that tells the agent they are
the user's own and not yet answered, and that what the cut turn did may
be half done. Each message stands once in the thread, where it was
written, and one that carried others says so under it.

A slash command Claude Code would run goes alone, as typed, and carries
none of them: a message whose very first character is a slash, followed
by the name of a command the agent lists, or, before it has listed any, a
name shaped as one, with no images. Its turn, sent or running, neither
ends them nor adds it to them: they wait for the next message that is not
a command. A command the limit refused joins them, and goes again as
words in the note. The same holds for what
else waits to go ahead of the user's next message, the agent picked on
the composer, files put back and a note of the sessions it started.

A message that carried them stands for them all from then on. They end
when a turn that answered a message carrying them finishes. Until a
message has carried them, a turn answered after the limit reset ends them
too, as does any answered turn where when the limit resets is not known;
a turn answered before the reset leaves them in place. A message that
carried them and failed to send is carried by the next message with what
it carried, and then stands in the thread as taken, so a message written
while it was on its way is neither lost nor sent twice.

What is carried of a message is what the user typed on the composer,
apart from the notes Chord joined ahead of it. The window keeps,
between runs and for the last thousand messages the user sent in any
session, how many characters and images at the end of each message the
user typed. After a reload or a restart the history is laid again from
the transcript, which records the limit's refusal of each turn, so the
refused turns and the user's words are both known again. That count is
all that shows a message to be the user's. A message from another
session, a plugin or Chord passes on what it carried, and its own
words are not carried as the user's. A message the window kept no count
for and whose sender it does not know, sent by an earlier version, pushed
out by later ones or lost with the window's storage, is left out of the
note, so nothing unknown is passed off as the user's word. The thread
says under the message that went on how many could not go with it, once,
and asks the user to send them again.

The note goes after the briefing's end line, outside the quoted records,
and every message in it is framed by a line that says how many lines it
has, so no line a message holds can close the note or start another
message. Only messages that stand in the thread as sent to the agent are
carried, never a record quoted in a briefing, a note, a tool's answer or
a page, and no session or plugin may send a line that opens or closes the
note. A later briefing quotes the message that carried them without the
note, so the user's words are quoted once.

A message that failed to send and carried nothing is not
kept between runs, so one that failed before a reload or a restart is not
carried after it. A message the window can show neither to be the user's
typing nor to be another's is not carried at all: the user is told to
send it again. A message the window still has on its way, because sending
it never settled, holds the others back until it settles. A message the
core reported sent but that the agent never took is carried once the core
is idle, and would go twice if the core then took it after all.

### Reading the limits with no session

The window asks for the figures of every distinct login in use: those of running sessions and the session on screen. Sessions retain their resolved folders when an account changes or is removed. It asks the
core of the machine the session's project is on, so a remote project's
login is read on that machine, under its saved folder. The first time the window asks for an account it takes the figures
the machine kept, so they show at once with their age, and then asks for
a read. After that it asks every minute while the window is in use, and
at once when a session comes on screen. The window is in use while it is
shown and the user has pressed a key, used the pointer, scrolled or
brought the window forward in the last ten minutes. A window left alone
asks for nothing, and the first act after that asks at once. A question
that fails says nothing, and the next minute asks again.

With each question the window says whether a session of the account
worked since its figures were read: one is at work now, or was seen at
work after the read. The core reads an account only when a read is due:
when the newest full read of its limits, the core's own or one an
in-Chord session's harness answered, is five minutes old where a session
worked since, or half an hour old where none did. A question can also
name a time that figures read before say nothing of, as the wait for a
limit to reset does, and a read is then due where the newest is older
than that time. An account nobody here
worked on can only have moved through its use elsewhere, on another
machine or the web, and its figures show their age while they wait. What
an in-Chord session reports counts
on its way to the window, so an account whose session keeps reading is
not read again while its reports keep coming. A read of an account already
under way is not doubled, and one read runs at a time on a machine, so a
window with many accounts has them read one after another. A read that
fails holds back the next for a minute, then for twice as long after each
failure since, up to an hour. An account whose directory is not there is
not read.

A read starts the harness's own binary under the account's directory, in a
folder of Chord's own beside its file that only the user can
write, so no settings anyone else left in a shared folder are found.
Claude Code runs as a stream that answers control requests, with no
conversation saved, none of the user's servers started, in its safe mode,
which leaves the user's hooks, plugins and instructions unloaded, and with
the user's own settings alone, never a project's or a folder's. Safe mode
and the settings are asked for by flags, so a version without them
refuses to start and the read fails quietly, rather than starting with
everything loaded. It is asked the usage control request above and
nothing else, which reaches
no model: the answer itself says the process spent nothing. Codex runs its
app-server with its plugins off and is asked for its rate limits after its
handshake, with no thread started. A read has twenty seconds from the
start of the process to its answer, and takes about a second, most of it
the harness's start. The process's input is then closed, which ends it, and
whatever is left of its process group is ended a moment later.

The core keeps the figures of each account's last full read in a file of
its own in Chord's directory on the machine, for the 32 accounts
read most recently. A version before this one does not read the file, and a
version reading it leaves out an account or a limit window of a shape it
does not know.

## Failure

The harness's protocol has no published format, so the code that reads it is
kept apart and reads defensively, as the transcript readers are: an
unknown message or field is ignored, a line that is not JSON is skipped,
and a request from the harness that Chord does not handle is refused
rather than left unanswered. A line longer than a few megabytes is skipped,
with an error that says so, unless it tells of a hook's run, which the
thread can do without. The driver still sees its bytes pass, and a
tool call whose result was in it finishes at once as failed and cut short.

Every wait on the process has a limit. The harness has a minute and a half
to say it is ready, and is ended with an error if it does not. A line it
does not take within half a minute means it has stopped reading: the
session is ended with an error, so that nothing queued behind the line is
written late. A control request it does not answer within half a minute
fails, and the session goes on. A message handed to a harness that takes
one at a time, and that the harness has not named within half a minute,
in a turn's start or as dropped, is dropped, and the next one goes.

A Codex permission request or question still waiting when its turn ends is
answered no, so Codex is not left holding it, and withdrawn with no
answered event before it; a form from an MCP server is answered as put
away unanswered instead. A request on a line too long to read
is answered no from what the start of the line says. What Codex says of a
thread other than the session's own is left out, except what its
subagents' threads say of their runs and requests, as [Codex's
subagents](#codexs-subagents) describes. A request from any other thread
is answered no.

The harness runs in a process group of its own. A harness the core ends, on a
stop or after an error, is first asked to end with a termination signal,
and is killed with its whole group, its MCP servers among it, if it is
still there a few seconds later. What is still in the group once the harness
has ended is asked to end too, and killed if it is still there a moment
later. Claude Code runs a command it leaves in the background, such as a
dev server, in a process group of its own, which killing the harness's group
does not reach. It ends those commands itself when it is asked to end, so
a stopped session takes them with it, but a harness that is killed
outright, or that dies, leaves them running. Codex runs each command in a
process group of its own too. An interrupt ends the turn; a command Codex
has said it started is left running, and one it has not yet said it
started ends with the turn. Codex ends the commands left running itself
when its stdin closes, so a stopped session takes them with it, but a
Codex that is killed outright, or that dies, leaves them running. Every
in-Chord session is stopped when the app exits, and when the daemon's
stdin ends on another machine. On exit the windows and the Dock icon go at
once, and the sessions are stopped while the app finishes in the
background, with the same waits as ever; the app is gone when the last
session is, and at the latest after 15 seconds. A second quit meanwhile
is ignored, and nothing brings a window back. A second launch on Linux
and Windows opens nothing, and on macOS the folders an `open` names
meanwhile are dropped, so open them again once the app has gone.

A connection to another machine that goes
away ends its sessions for the window, once each, with an error saying
why. The tool server's configuration for a Claude Code session, and a
workflow's instructions for one, are each a file only its owner can read,
under a name that cannot be guessed, removed when the session ends.

Events go out in order through a thread of their own, so a slow window or
connection never holds up a command. While too many wait for it, streamed
pieces of text, thinking and a tool call's input and output are left out,
and the next event to go out after them is a skipped event saying how many;
the whole that follows each piece holds all of it. Whole events and the
answers to commands are never left out. When still more wait, the core
stops reading the harness's output until there is room, which in time holds
up the harness rather than any command. A process that dies fails the turn
it was in, finishes its open tool calls, withdraws what it asked, drops
the messages that waited, says what its last words on stderr were, and
ends with **ended**, so a session never hangs and never brings down the
core.

## Codex's subagents

Codex starts its own subagents as threads of their own, each naming the
session's thread as its parent. The session follows them through Codex's
calls on them. A call that starts one is the call it belongs to, and names
its thread when it has started; the role Codex gave the thread, such as
`explorer`, and its nickname are held from the thread's start until the
call names it, and go out on the task. The call's start starts the
subagent's first run as a task whose id is the thread. Each later run of
work in the thread is a task of its own, under the call that set it
working: a call that writes to it, gives it a follow-up task or resumes it
starts the next run, and so does a thread that Codex gives as at work again
after its run ended. Each such task is named by the thread and the call,
and by a count where one call sets it working twice. A run ends with the
first state Codex gives for the thread that says it ended.

Codex's other calls on its subagents are steps of their own, of the kind
`subagents`. Its input says the act in `act`: `wait` on them, `message`
them, give them a `followup` task, `interrupt` their work, `stop` them for
good, `resume` one that was stopped, or `list` them. It names the
subagents' threads in `subagents` and holds any message in `prompt`.

A subagent's requests are the session's to answer, under the call that
started it, and dock in the session's conversation. Only a subagent at work
for the turn that runs may ask: a request from any other thread is answered
no. When a subagent's run ends, whichever of its turns asked, what it left
asking is answered no and withdrawn.

Subagents live as long as the turn. When the turn ends, one that Codex
has not said ended ends with no word of how, its requests are withdrawn,
and none works for the next turn until that turn sets it working. A
history of a Codex conversation lays the same tasks from every call on its
subagents in each turn.

A subagent's own conversation is read as any Codex thread is, by its
thread id, so each read starts a `codex app-server`. A thread that is a
subagent's is left out of the conversations Codex lists for a project, and
is never taken for the thread a session just started.

## What has no event

The words and calls of Codex's own subagents, which it keeps as threads of
their own and which the window reads from Codex's records, have no event.

A form an MCP server asks a Codex session to show is a question event,
one question per field, in the order the server lists them. A field of
text or a number takes the user's own words, a yes or no field offers Yes
and No, and a field with a list of values offers their titles, one or
more picked. Every question opens with the MCP server that asks, and says
what its field takes where the form sets it: a number's range, the length
of text, how many picks, or the format of a date, a date and time, an
email address or a web address. A field the form does not list as
required may be left blank, and is then left out of what goes back; every
field may be when the form lists none. A required field that takes several
picks and may hold none may be left blank too, and goes back as an empty
list. A form with no fields offers only Continue. Answers the form does not take, a word where it wants a number,
text too long, a whole number too large to send exactly, or text plainly
not in the format asked for, are turned back with why, and the question
stays open. Declining the question
declines the form, and a message sent while it waits, or the turn ending,
puts it away unanswered. A form with a field of another kind, more than
16 fields or 64 choices, or choices that read alike, is declined with a
notice that says so.

A request to open a page is a `permissionAsked` event with the page's
address under `page` and the server's name as `tool`, offering allow and
deny. The window opens the page in the browser and then allows it, which
accepts; deny declines, and a message sent while it waits, or the turn
ending, cancels. The message settles it as it does a question, told as
`answered` with `deny` and the message under `inChat`. A page that is not
plain `http` or `https` with a host is declined unasked, with a notice.

An MCP server that needs signing in again is an `mcpSignIn` event in state
`needed`. The window asks for the sign-in with `integrated_sign_in`, whose
answer is the page to open in the browser, and the events go on to
`signingIn`, then `done`, or `failed` with Codex's words why. Each event
carries under `login` the command that signs in from a terminal, `codex
mcp login` with the name quoted where a shell needs it, which the window
shows for a session on another machine. Only the end of the latest
sign-in to a server is told, matched by the login id Codex gives, or by
the server's name where it gives none, so a sign-in tried again never
hears that the one before it failed. Codex refreshes the MCP servers of
its loaded threads once a sign-in succeeds, so the server's tools are
there from the next message without a reload.

## History

What a Claude Code conversation said before is read from its transcript,
the file the harness writes as it goes. Chord looks for it under the
project's folder in the account's configuration directory, and under the
folders of the directories inside the project, a worktree among them, since
the harness files a session by the folder it ran in. A session resumed in
another folder is written there again under the same id, and the copy
written last is read. Only a plain file is opened, and a request that names
no project names no transcript. A session with no transcript there is an
error that names the directory looked in. A session taken up again with
none goes on with an earlier stored conversation of its row, or fresh, as
[going on from the notes](reference/sessions.md#going-on-from-the-notes)
describes. The account's directory is the
settings' word, so a session the window starts before it has the settings,
as one brought back at a start can be, is read once it has them, as its
harness is started.

The transcript comes back as the events a live session would have sent, in
order, each with the time its entry was written: each message of the user's
with its text and images, each turn with the model it ran on and how long it
took, text and thinking whole, tool calls with their input, result and the
files they changed, plans, and compactions. A message the user sent while
the agent worked is taken into the turn it was in. Something the agent was
told by itself, such as that background work finished, begins a turn with
no message, and an interrupted turn ends as interrupted. A call left with
no result when its turn ended failed, as a live session's does. What a
subagent said and did is read from its own transcript, beside the
session's, and goes under the call that started it.

A command the user ran themselves, here or in the harness's own terminal,
comes back as a command that was done, under the id of the entry that
gave it: the line typed, what it printed, and its exit code, which is 0
where the harness wrote none. The harness writes such a command in one entry
or in two, the line first, and writes a placeholder where it printed
nothing, which is read as no output. One the harness took while a turn ran
comes back in that turn.

A transcript can hold turns the user went back on. The conversation is the
line from the last entry back through each entry's parent to the first,
past a compaction to what it compacted, with the results of calls the harness
made at once, which hang off their calls. Where that line breaks off at a
parent the transcript does not hold, every entry is kept in the order
written. A last turn with no end in the transcript, no stop of the harness's
own and no note of how long it took, is left open, as one that may still
run. A conversation the core holds at the point it went back to is read as
far as that point, as described under [going back](#going-back).

The format is internal to the harness and changes between versions, so the
reader is kept apart and reads defensively, as the title reader does: an
entry it cannot read is skipped, never an error; a last line still being
written is skipped; a line of more than a few dozen megabytes is passed
over without being held; nothing written after the file was opened is read;
and of a transcript larger than half a gigabyte only the end is read. It is
read twice: once for each line's ids and parent alone, to find the lines
that make up the conversation, and once for what those lines say, each made
into its events and let go before the next, so no more than what is kept is
held at once. The second reading reads the same bytes as the first, though
the file grows between them. Long content is cut down further than a live
session's and flagged: a tool's output and each string of its input to
sixteen kilobytes, a changed file and a command's output to sixty-four,
and a block of text to a quarter of a megabyte; an image larger than four
megabytes is left out; and a history of more than thirty-two megabytes in
all leaves out its first turns and says so.

What a Codex conversation said before is read through Codex itself, which
keeps each thread's turns and their items. For each read Chord
starts a `codex app-server` of its own under the account's home, in the
session's folder, with its plugins off so that it starts nothing, and ends
it, with anything left in its process group, once the read is done. So a
thread is read whether a session of it runs or not. Codex gives a
thread's turns a page at a time, newest first, each with its items. A
page too long to read is asked for again a turn at a time, and a turn
too long for that without its items, which then come a page at a time,
and a page of those too long to read comes again an item at a time.

Each item comes back as the event a live session sends for it, under the
same id: a message of the user's under the id the window sent it with, or
Codex's own for one sent elsewhere, with its text and images; text and
thinking whole; commands, edits, MCP and other tool calls with their
input, result and the files they changed; plans; and compactions. A turn
answers the first message of the user's that comes before anything the
harness said in it, and a later one was taken into it. A turn with no
message is one the harness began by itself, and a compaction in such a turn
was asked for, while one in a turn the user began was made because the
context was full. Codex's app-server names no model for a turn, so a turn
read from it names none. An item of a kind Chord does not know is
skipped. Codex keeps no record of a plan's steps or of a turn's diff, so
neither comes back. A command an interrupt left running comes back as
failed once it has ended, and not at all while it still runs. A command
the user ran themselves comes back as a command, under Codex's id for it,
with the line as typed, taken out of the shell Codex ran it with: running
while its turn still runs, done with its exit code and output, timed out,
stopped where its turn was interrupted, or failed. Codex keeps no output of
one stopped or out of time. A turn that only ran such commands is no turn
of the harness's. A thread kept by an older Codex, which kept less, comes
back with its messages and what the harness said, under ids of Codex's own
that differ from those its live events had.

Read from a process of its own, a turn that still runs comes back as
interrupted with no time it completed, where one that was interrupted has
one. So the newest turn is left open while it has no end, for the
session's own events and snapshot to settle, and an older one Codex never
ended was interrupted. A call left running in a turn that ended failed.
Long content is cut down as a transcript's is. Turns are read newest
first until the history holds as much as it may, and the older ones are
left out and said to be. An item too long to read ends what is read of
its turn, and a turn none of whose items can be read ends the reading, as
does a read still going after twenty seconds; what was read is kept, and
its start is said to be left out. A thread Codex does not have, a Codex
too old to give a thread back, a Codex that is not on the PATH and one
that answers nothing in time make the read fail, with why in a few plain
words, and the window says the earlier messages could not be read, and
why. Reading needs no login.

The [phone](reference/phone.md#images-in-earlier-messages) reads thumbnails
and full images in parts. The desktop window asks for a history with its
images apart. Each image then comes
with its media type and a reference in place of its data: the message it
went with and its place among that message's images. A Claude Code
transcript leaves each image's data out as it is read, so a history holds
none of it at any point; a Codex thread's are taken out once it is read.
An image that has no data in the record has no reference, and the window
says it is no longer available. The window reads an image by its reference
when it comes within a screen of the view, and the core answers with the
data of every image asked for in one reading of the conversation's record.
A Claude Code transcript is searched for only the messages asked for, from
all of it rather than as far as the conversation is held or as much as a
history keeps, so every reference a history gave reads while its message is
in the file, also after the conversation went back to before it or grew
past what a history holds. While one reading of a history runs,
the images asked for meanwhile wait for the next, so a conversation is read
once at a time however many of its images come into view together. An image
stands as an empty frame of its size until it is read, and one whose
conversation no longer holds it, or can no longer be read, says it was not
read. A read image is held only while it is drawn, and read again when it
is drawn again. An image of an earlier message that goes out again with a
new one is read first, and what is sent to the same run after it waits
behind it, so the agent takes messages in the order they were sent. A core that does not know the request for images
apart sends them inside the history, as a window that does not ask for them
apart gets them, and the window draws those as they came.

## Drawing a conversation

What a window that draws an in-Chord session can rely on, and what it
has to do itself:

- **Order.** A session's events come in order. The first ones can arrive
  before the start answers, so the window keeps the events of an id it
  does not know yet. A change of settings, a snapshot and going back
  answer after the events they caused, going back after its rewound and,
  for a session started again, after the end of the one it went back
  from. The other commands answer once what they wrote
  reached the harness, or the harness said it took it, and what they cause
  can come after, such as the end of an interrupted turn.
- **Going back.** Claude Code goes back by ending the session and starting
  another, whose events can come before the answer names it. So the window
  holds what the old session says from the call until the answer, keeps
  the events of the id it does not know yet, as for any start, and on the
  answer binds the row to the new session and plays what it kept. The
  window that asks cuts its thread and puts the message's words in its
  composer at once, so they can be edited meanwhile, and makes both whole
  again where the answer says the conversation did not go back; another
  window cuts its thread at rewound, which comes before the answer. A
  message sent meanwhile waits in the window until the answer, since the
  session refuses one while it goes back, and goes only where it went
  back. What the window marked as told in a message gone back on, such as
  a report of a session it started, counts as not told again. Files put
  back while the conversation stayed as it was, with only the files or
  where the answer says the conversation went on whole, leave the harness
  believing what it changed in them stands, so the window tells it ahead
  of the user's next message.
- **The conversation's id.** The session's row, and resuming it, need the
  conversation's id. For a harness that makes its own ids the start
  answers with none, and the id is known only from ready.
- **Streaming.** Text, thinking and a tool call's input stream in pieces,
  then come whole. The pieces can have a gap, which a skipped event marks,
  and the whole holds all of it. A block or an input can also end with no
  whole after it, when the turn is interrupted or the harness dies; the end
  of the turn, or of the session, is then its end too.
- **Messages.** A message's id is the window's own, chosen before it is
  sent. A turn names the messages it answers, several where the harness
  took them together; a turn that names none is one the harness began by
  itself. The first message event for an id carries its text and images,
  so a second window can draw a message it did not send.
- **Commands.** A command's id is the window's own too, and its first event
  carries the line typed. One that runs while a turn does is drawn below
  the thread, with the messages that wait, and takes its place in the
  thread once the turn is over. Claude Code's record of a command is
  written under the window's id, so the history names it as the events
  did; Codex gives a command an id of its own, which the history names.
- **Requests.** Each permission and question is settled by an answered or
  a withdrawn event, whichever window answered it, and a withdrawn one is
  over even where no answered event came before it. The answer to a
  secret question is not in it, so a window can show that the question
  was answered, but not what with.
- **The end.** Nothing comes after ended, and no last state comes with it:
  the open tool calls, the turn, the open requests and the waiting
  messages are closed first, then the session ends.
- **History.** No event is kept or played back. A window that comes to a
  session late, after a reload or as a second window, listens first and
  then asks for a snapshot and for the history. It lays the history first,
  then the events it heard meanwhile, then the snapshot, which says what
  no transcript holds: the state, the settings and what the harness offers,
  the requests waiting for an answer, which it can still answer, the
  messages that wait for a turn, the tasks still running, and the
  account's limits. The snapshot's `seq` is that of the last event that
  went out before it, so the window lays the events it heard up to there
  under the snapshot and plays those after it over it, as they came. The
  row is settled once those are played, so a request answered while the
  snapshot was on its way does not ring, and an event numbered at or
  before the snapshot's `seq` that reaches the window after it is passed
  over. Every request the core waits on is then open in the window, also
  one asked while the snapshot was on its way, and nothing the snapshot
  settled comes back. A request asked again under the id of one still open takes
  its new content; asked under the id of one settled, it is a request of
  its own, and the settled one stays as it was. From an older core, which
  numbers no events, the events heard meanwhile count over the snapshot
  where they say the session's state, whether a turn runs or that a
  request was asked, answered or withdrawn, the last of them that says so
  winning; where the window kept fewer of the events heard before it took
  the session up than came, only those heard after it did count so. What
  the snapshot holds of the settings, the efforts and the tasks then
  stands over what the events after it said. What both the
  history and the events hold, a call, a block of text or a message, has
  the same id in each, so it is drawn once. The part of a turn still
  running that the transcript does not hold yet, such as a block still
  streaming, comes in the events that follow, and the snapshot says
  whether the turn the history left open still runs. Since what is read
  holds part of the run being played, the window waits a few seconds for
  the history before it plays the events, and lays a history that comes
  later above them. A snapshot that fails, as for a session the core no
  longer runs after a restart, says nothing runs from before, so all that
  is read is from before and a turn it left open is over. A resumed
  session's past turns are read the same way, and the snapshot's time for
  when this run began places it among them. A session started on a
  conversation it resumes does not wait: all it reads is from before, and
  it goes above what the session says from the start.
- **Content.** Images in a tool's result and a command's output kept apart
  from its errors or its exit code arrive as plain text. Long content is
  cut down and flagged.
- **Hooks.** Chord's hooks still fire for an in-Chord session.
  Its state comes from these events, and the hooks' are left alone.
- **The sessions pane and the tools.** The browser tools and the
  orchestrator's waits act only for a session the window shows as a
  running row whose token the call names, so an in-Chord session needs
  such a row for its agent's tools to work. The orchestrator's send
  reaches an in-Chord session as a message, and its read answers with
  what the agent last said and did. A message the user sends a session
  that started others can carry Chord's note on them ahead of the
  user's words, which the window shows apart; see
  [orchestrator](reference/orchestrator.md#when-the-user-writes-to-it).
  Past sessions are listed from the transcripts, in-Chord ones among
  them.

## Message authors

The core carries and keeps the author of a message separately from the
computer that sent it. Other windows and phones draw that author too.
See [message authors](reference/sessions.md#message-authors).
