# Plugins

Follow the [plugins guide](../plugins.md) to enable a plugin. To build one,
start with [Writing one](#writing-one) and check the interfaces below.

A plugin can add agent tools, commands, actions under the file tree
and a view in the changes pane. It runs with your privileges on the
machine that holds the project. Chord controls how the window displays
plugin output. The plugin process can read and write files you can access,
including Chord’s own data. Enable only plugins you trust.

## Where plugins come from

**Settings** › **Plugins** offers three plugins from the built-in source.

- **todos** lists TODOs in code and notes for the project.
- **git** shows the branch, changes, stashes and commit graph.
- **github** uses `gh` to show pull requests for a session and its
  children, checks, reviews and requests for your review. Ask it to
  watch a pull request for the session.

A source is a git repository, with a ref, or a directory on the machine
for one being written. A source holds any number of plugins, named in one
manifest at its root, `workbench-plugins.toml`, the way a compose file
names its services:

```toml
[[plugin]]
name = "github"
path = "github"
description = "Pull requests, checks and review comments for the branch."
version = "0.2.0"
run = ["node", "dist/main.js"]
build = ["npm", "run", "build"]
tools = ["pr", "checks"]
sections = ["Pull request"]
view = "wide"

[[plugin]]
name = "git"
path = "git"
description = "Commit, stash, pull, push and a graph of the branch."
version = "0.1.0"
run = ["node", "main.js"]
tools = ["commit"]
sections = ["Git"]
view = "full"
```

Each plugin has a name, which is its identity everywhere, a path to its
directory under the source, a line of description, a version, and the
command that runs it: a runtime found on the login shell's PATH, `node`
above all, with a script, or a binary per platform. A plugin whose script
is made rather than kept in the repository names the command that makes it
as well, run where the plugin is and before the process starts; fetching
what that command needs is the command's own business. What the plugin
declares, tools, sections, a view and how much room the view wants, is
listed so the settings can say what enabling it means before it has run.

In **Settings** › **Plugins**, choose **Add a source…**. Enter the
**Repository URL or directory** and, for a repository, an optional
branch, tag or commit in the **ref** field. Choose **Add**.

For a Git source, Chord clones the repository, pins the commit that was cloned, validates the manifest, and lists its
plugins, every one of them off. Validation reads the manifest, checks that
every path stays under the source, that the runtime the plugin runs on is
on the login shell's PATH, that the program its build runs is there too,
that every declared name is a plain identifier, and that no plugin in any
source has the name of another. A plugin with a build is not asked for its
script at this point, since the build is what writes it. A source that
fails says why on its row, "needs node", "manifest invalid at line 12",
"could not clone", and adds nothing.

Enabling a plugin shows what it declares once more, "two tools, one
section, a wide view, runs node", and that it runs with your privileges,
and asks once. Enabling is per install: every project, every machine.

A source stays at its pinned commit. The app checks each source for a
newer commit once a day while it runs and on request from the settings,
and marks the row; updating is a choice made per source, never made for
you. Removing a source stops and removes its plugins.

Chord knows some sources already and offers them from the first
launch, from a built-in list.
The list carries each source's repository and ref, and the name and one
line for each plugin the source holds, so the settings can name a plugin
before anything has been fetched. Every plugin is off and nothing is
cloned until one is turned on. Turning one on asks what any other plugin
is asked, where it comes from and that it runs with your privileges, and
agreeing fetches the source with git, pins the commit, and starts the
plugin. Once fetched, a source Chord knows is checked, updated
and removed like any other; removing it takes the clone away and leaves
the source offered again.

### Plugins on other machines

With [account sync](settings.md#chord-account), check **On your
other machines** in **Chord account** for plugins enabled elsewhere that
need installing here. Add the source on this machine before enabling them.

### Joining the known list

The built-in list holds one entry per source: an id, the repository to clone and
the ref to clone it at, and the name and a line of description for each
plugin, taken from the source's manifest in the words it uses. A pull
request that adds an entry is how a source joins the list. The build
reads the file and fails on an entry that is missing anything, whose id
is not a plain identifier, or that names a plugin twice, so a list the
app cannot use never ships.

An entry whose repository has moved lists its former addresses. A source
fetched under one of them is moved to the current address when the app
starts: the clone's remote and the stored location change together, and
the source stays the same source, with its plugins turned on and its
builds remembered. A move that fails leaves the source on the address it
had, and the next start tries again.

What a reviewer looks at is the source itself: that its manifest
validates, that each plugin does what its line says it does, and that no
plugin is named as one in another listed source is. A listed plugin runs
with the user's privileges like any other, so being on the list is the
project's word that someone looked, and nothing more.

## How a plugin runs

The core owns plugin processes, the app's own core for projects here and
the daemon's for a project on another machine, so a plugin is where the
project is and the window only draws. A plugin runs as one process per
machine, started when it is turned on and when the app comes up, and
stopped when it is turned off. A process that dies is started again, with
a growing pause between tries; its sections and its page go while it is
away, and the settings row says what happened to it, with the last line it
wrote to its error output when it left one. One that dies five times in a
row before greeting the app is broken rather than unlucky, and is left
alone until it is turned off and on again.

A plugin that declares a build is built before its process starts: the
first time it is turned on, and again when its source is updated to a
newer commit. The build runs where the plugin is, with your environment,
and the settings row says "building" while it goes. A build that fails
leaves the plugin failed, with the last line it wrote on the row, and
nothing is started. Turning a plugin off and on again builds nothing a
second time. A source that is a directory has no commit to remember a
build by, so a plugin in one is built every time it starts.

The process speaks JSON lines over its standard input and output, the
same shape the daemon speaks. It is told about every open project on the
machine and every session in them, and every message about a project
names the project, so one process serves them all. A project opens for
the plugin when the first window reports it. It closes when no window
reports it. A remote window’s [project list](remote.md#project-reports)
survives a dropped connection.

From the app to the plugin: a greeting with the app's version and the
projects open; a project opened or closed; a session started or ended;
the tree moved; a shell command a session ran, for a plugin that asked to
hear it; one of its commands picked in the palette; an action taken, with its row, any input given and the session
whose section it is on; a tool called, with its arguments and the session that
called it, by the harness's own id as the session events give it, or none
where that is not known yet; a message from the plugin's view; what came
of a line it sent or told a session; a request to stop.

From the plugin to the app: a greeting with its name and version and the
full shape of what the manifest declared, the tools with their
descriptions, input schemas and whether each only reads, the sections with their actions, the view
with its width; a section's rows for a project, with its title, its line
of detail and whether it starts folded, sent whenever they change, for the
project or for one session in it; its commands for the palette in a
project; a mark on a session's row; a web
address to open in the user's browser, a session to start or a line for a
session it started, each in answer to the user; a line for a session it
heard from, unasked, for a plugin allowed to; the result of a tool call,
an action or a pick; a place to open in the viewer, a
file's diff, files to present, or a line for a session's row, the same
means the agent has; the view's page and the data the view shows. The app
never polls a plugin, and a plugin that has nothing to say stays silent.
A line for a session's row names the session by the harness's own id, as the
session events give it, and the app puts it on the row of the running
session it started with that id. A line naming an id the session events
have not given, one it is not running, or one two running sessions share,
lands on no row.

A plugin gets the project path, the session events, the tree events and
the commands it asked to hear, and nothing else from the app. What it knows about the repository it finds
out itself, `git` and `gh` on the machine, as the agent does.

## What a plugin looks like

The manifest names the tools, sections, palette commands and view; it holds no code for
them. The `run` command is the plugin's one entry point, started in the
plugin's own directory, and everything named in the manifest arrives at
that process as a message with the name in it. A tool call is one line on
stdin:

```json
{
  "type": "tool",
  "id": "c1",
  "name": "pr",
  "arguments": {},
  "project": "/srv/orbit-api",
  "session": "6f2a…"
}
```

and the plugin's answer is one line on stdout with the same id:

```json
{
  "type": "result",
  "id": "c1",
  "content": "#42 Retry with jitter · checks 3 of 4 passed · 2 comments"
}
```

A section's rows come from the plugin the same way, one line whenever they
change:

```json
{
  "type": "section",
  "id": "status",
  "title": "Git",
  "detail": "main, 2 ahead",
  "folded": false,
  "project": "/srv/orbit-api",
  "rows": [],
  "actions": [{ "id": "commit", "label": "Commit" }]
}
```

An action on a row comes the same way, `{"type":"action","id":"a7",
"section":"pull-request","action":"open","row":"checks/lint","input":{},
"project":"…"}`, the section named by its id, and is answered with a
`result` too. The plugin decides
what each name does; the app carries names, ids and arguments and nothing
more. Written with the helper package, a plugin is a handler per name:

```js
import { plugin } from "@elva-labs/workbench-plugin";

const p = plugin({ name: "github", version: "0.2.0" });

p.tool(
  "pr",
  { description: "The branch's pull request, its checks and review comments." },
  async ({ project }) =>
    text(
      await gh(project, [
        "pr",
        "view",
        "--json",
        "title,statusCheckRollup,reviews",
      ]),
    ),
);

p.section("pull-request", {
  title: "Pull request",
  actions: { refresh: { label: "Refresh" } },
  rows: async ({ project }) =>
    (await checks(project)).map((check) => ({
      id: check.name,
      label: check.name,
      state: check.conclusion === "success" ? "ok" : "failed",
      actions: { open: { label: "Open", default: true } },
    })),
});

p.action("pull-request", "open", ({ row, openUrl }) => openUrl(row.id));
p.on("tree", ({ project }) => p.refresh("pull-request", project));

p.run();
```

Without the helper it is a loop over stdin lines and a switch on the
message's type, in any language that can read and write lines.

A field the app does not know is ignored, in either direction, so a plugin
written for a newer app runs on an older one and the other way round. A
plugin that sends none of the session sections, marks or web addresses
below works as it did before they were there.

## Sessions

A session started or ended is one line, sent for every session the core
starts in an open project, and again for each one running when the plugin
greets the app:

```json
{
  "type": "session",
  "event": "started",
  "id": "6f2a…",
  "project": "/srv/orbit-api",
  "cwd": "/srv/orbit-api/.claude/worktrees/retry-jitter",
  "name": "Author: jitter",
  "worktree": true,
  "branch": "retry-jitter",
  "startedBy": "41c0…",
  "continues": "b83d…"
}
```

`id` is the harness's own id for the session, the one every other message
names it by. A session the harness has not yet given an id is told once it
has one. `cwd` is the folder it runs in.

`name` is what the session's row reads as, up to 200 characters, and null
while nothing names it. It is on every session line. A name can go again,
as when a terminal's title names nothing any more, and is null from then on.

`worktree` is true only when `cwd` is a worktree the app made for this very
session. A later session started in that folder, a session in the main
checkout, and one in a worktree someone else made all say false, so a
plugin that maps things to a session by its branch can do it only where
the branch is the session's own. `branch` is the branch the worktree was
made on, and it is there whenever `worktree` is true. A session keeps
both when it is resumed, by the user from its history or by the session
that started it.

`startedBy` names the session that started this one, when another session
did and is still known to the window. A session the user started has none.
It is the starter's id as it is now: a starter that takes another id, as
`continues` below describes, is named by the new one from then on.

`continues` is on the lines of a session whose row in the app went by
another id right before, and is that id. Any change of a row's id gives
it, as when its session goes on from its notes as a fresh conversation, as
a large one left to rest does, when the user resumes whole the
conversation it went on from, when the user goes back to before the first
message of a conversation or undoes that, and when a row not yet spoken to
starts again under another workflow. The move can go either way: a
conversation resumed whole names the fresh one it was left for, and a
session named by `continues` before can name the one that had named it. A
plugin that keeps something by a session's id can move it to the new one
when it hears this. That covers the sessions it started and then stopped,
which are not told again under the new id. It names only the id right before:
a row that has moved twice names the second id, not the first. A session
whose row has only ever had its id has none.

`ref` is on the lines of a session the plugin itself asked to start, as
the plugin gave it with the start, and only on the lines that go to that
plugin. Every other plugin is told the same line without it. A session
that goes on from its notes under a new id keeps it.

A session that ends is told with the same fields and `"event": "ended"`.

A line is sent again, with every field as it is now, when what it says
changes:

- A running session whose `name` changes, by the user or by its agent, or
  goes, is told again as `started`.
- A running session that takes another id is told as `started` under the
  new one with `continues` naming the id before, on a second line where
  the first did not have it yet.
- When a starter's id changes, each running session it started is told
  again as `started` with the new `startedBy`. Those that have ended and
  are still on the starter's list of sessions are told again as `ended`,
  where `worktree` is false once the worktree itself is gone. A session
  its starter stopped is off that list and is not told again, so a plugin
  moves it by the `continues` of the starter's own line.

So a `started` line for an id the plugin already has is news of the same
session and not another start, and an `ended` line may name a session the
plugin has heard end before, or has never heard of. A change on a machine
that is away from the window is told once it is back.

## Hearing commands

A plugin can ask to hear about some of the shell commands sessions run.
The manifest lists the beginnings it wants, up to 16 of up to 200
characters each:

```toml
[[plugin]]
name = "github"
commands = ["gh pr create", "gh pr merge", "gh pr close", "gh pr ready"]
```

When a session in an open project runs a command that matches one, the
plugin is told once the command has finished. Chord hears a conversation's
commands, of any harness, from its own calls, and a terminal's only for
Claude Code, from the tool hook it installs there; the terminal sessions of
Codex and Antigravity CLI are not heard.

```json
{
  "type": "command",
  "project": "/srv/orbit-api",
  "session": "6f2a…",
  "cwd": "/srv/orbit-api/.claude/worktrees/retry-jitter",
  "command": "gh pr create --fill",
  "ok": true,
  "output": "https://github.com/acme/orbit-api/pull/42\n",
  "truncated": false,
  "withheld": false
}
```

`session` is the harness's id, as the session events give it. `cwd` is the
folder the command ran in, the session's own where the harness does not say.
`ok` is whether the line it ran in succeeded.

`command` is the matched command's own words, as written, from its program
to its last word. The rest of the line is never sent: not the commands
before or after it, not the `NAME=value` words that open it, and not the
`bash -lc '…'` it was wrapped in. Run as
`cd api && GH_TOKEN=x gh pr create --fill`, it arrives as
`gh pr create --fill`.

`output` is what the line printed, sent only when it can be that command's
alone: when every other command in the line prints nothing. Those are:

- `cd` to a folder, but not `cd -`, which prints where it went;
- `export` given only `NAME=value` words;
- `set` given only `NAME=value` words and options that print nothing:
  `-e`, `-u`, `-E`, `-C` and `-f`, alone or together, with `+` as well as
  `-`, and `-o` naming `errexit`, `nounset`, `pipefail`, `errtrace`,
  `noclobber` or `noglob`;
- a line of `NAME=value` words.

Anything else counts as printing: `pushd` and `popd`, `export -p`, `set -x`
and `set -v`, which print the commands that follow, and a bare `set -o`.
So does one of the commands above when it expands anything, with a `$`, a
backquote, `<(` or `>(`, since an expansion can print what it holds in an
error, as `${NAME:?$TOKEN}` does. So does one opened by `env`, `time`,
`exec`, `command` or `nohup`, and `env` alone prints the whole environment.
Otherwise `output` is null and `withheld` is true, and a plugin that needs
the result looks it up itself, with `gh pr view` for one. When it is sent,
`output` is the end of what was printed, at most 16 KiB, with `truncated`
true when there was more.

Each matched command is told once, however many ways the app heard it; a
line that runs two matched commands is told as two messages.

A plugin hears only commands that match what its manifest lists, and never
any other. The settings row of a plugin that lists any says what it hears,
"Hears when a session runs gh pr create, gh pr merge", and turning it on
asks with what it is told: that command's own words, its folder and
whether it worked, and its output unless another command in the same line
prints.

A command matches when one of the simple commands in it begins with the
listed words, word for word, with quotes taken off. A line is split at
`;`, `&&`, `||`, `|`, `&`, a new line, parentheses and backquotes, so
`cd api && gh pr create` and `gh pr list | head` are looked into part by
part. Words before the program are passed over: `NAME=value`, `env`,
`time`, `nohup`, `exec`, `command`, and the words of `if`, `while` and
their like. The script given to `sh`, `bash`, `zsh`, `dash` or `ksh` with
`-c` is looked into the same way, three shells deep, and the shell itself
is not a command of the line. A heredoc's body is text and is not looked
into, so `cat > notes.md <<EOF` with `gh pr create` among its lines tells
nothing. The program is known by its name wherever it lives, so
`/opt/homebrew/bin/gh pr create` matches `gh pr create`.

The app hears a command:

- in a session drawn as a conversation, from the tool call and its result
  in the harness's stream, of every harness alike;
- in a Claude Code session in a terminal, from the project's hooks; a
  command that fails there is not heard, since Claude Code runs no hook
  after a failed one.

The hooks hear shell commands only while an enabled plugin lists
`commands`. Then the project's hooks gain one more, run after each shell
command a Claude Code session in a terminal runs, which appends what
Claude Code gives it to the app's activity log in the app's own folder:
the command, and everything it printed to its output and its errors. The
log is cut back once it passes 512 KiB, and a command whose record passes
256 KiB is skipped unread. Turning on the first enabled plugin that lists
`commands`, or turning off the last, adds that hook or takes it out at
once in every open project whose hooks the app keeps. A project not open
then has it added or taken out when it is next opened, and until then the
settings show its hooks as outdated. A project's hooks log commands only
while they hold that hook.

Whether a plugin listens is kept in the app's own folder. An app and a
daemon on the same machine that share that folder both keep it, and the
later word wins: the daemon starting or changing its plugins can take the
hook out while a plugin of the app's listens, or put it in when none
does.

A command is not heard, and nothing is sent, when:

- the hooks are not installed, or are outdated, as the settings show
  them;
- a command in a Claude Code session in a terminal printed so much that
  its record passes 256 KiB;
- a Codex or Antigravity CLI session runs in a terminal, where Chord has
  no hook that reports a command;
- the user types it in a shell of their own;
- the session was not started by the app, or its harness has not given its
  id yet;
- the plugin is not running when the command finishes;
- the command runs it out of sight of the words: an alias, a shell
  function, a script, `eval`, `sudo`, an option before the subcommand
  (`gh -R acme/api pr create`), a `$(...)` inside double quotes, a
  heredoc's body, or a shell more than three deep;
- the session stops before the command finishes;
- more than 256 commands are running in conversations at once, when the
  app lets go of the ones it was waiting on.

## Telling sessions

A plugin can be allowed to write to the sessions it heard from, unasked:
to say a check failed or a review came in on the pull request a session
opened. The manifest says so, with the line the user is asked with:

```toml
[[plugin]]
name = "github"
commands = ["gh pr create"]
tells = "heard"
tells_why = "Tells a session when its pull request needs it"
```

`heard` is the one value `tells` takes. `tells_why` is one line of 80
characters at most, with no character that shows nothing, and is there
only with `tells`; a manifest that breaks either does not validate. The
settings row of such a plugin says what it says, and turning it on asks
the question with it: that the plugin may write to the sessions it heard
from, those that ran one of the commands it hears, called one of its
tools, or whose section the user ran one of its actions on, and that it
never starts a session or brings one on screen this way. A plugin turned
on before it declared `tells` is turned off when an update brings it, and
its row says it asks to write to sessions now, until it is turned on and
the question answered again. So is one that dropped `tells` and took it
back, and one whose leave an older version of the app wrote away. Turned
off and on again, a plugin keeps the leave it had.

The core keeps a record per plugin of the sessions it heard from: one
that ran a command it hears, one that called one of its tools, and one
whose section the user ran one of its actions on. Only a plugin allowed
to tell keeps one. It holds the 300 heard from last, is kept across
starts of the app, and is cleared when the source is removed or added
again. The window keeps a record of its own, as the core tells it of each
session heard from, and a line goes only to a session in both, in the
project it was heard in: both are files on the machine, which a plugin
running as the user could write. Nothing is told when the record begins;
a session learns of the plugin only from a line it is told.

```json
{
  "type": "tell",
  "id": "t1",
  "session": "6f2a…",
  "text": "The checks on #42 failed: lint."
}
```

`session` is the harness's id for the session, as the session events give
it, and `id` is the plugin's own, at most 128 characters, which the answer
names. `text` is at most 4 KiB, and a line that begins with `/` or `!` is
a command, not words, and goes nowhere. Neither does a line that holds a
line of the note the app tells a session its agent with, or of the note on
the user's unanswered messages, or that holds "From the … plugin, not the
user:" anywhere, which would read to the agent as another plugin's line.
A plugin tells one session 12 lines an hour at most, at least 10 seconds
apart, counted by the session's id and again by the session, so a
conversation named by the id it went on from as well as its own has one
budget. A line past either goes nowhere.

The session is told the text as the plugin's, behind "From the github
plugin, not the user:", which tells the agent who wrote it. A conversation
shows it as the plugin's words, without the lead. The window stays where
it is: the session is not brought on screen. With several computers
connected, the app's own window on the plugin's machine delivers the
line. Without a window there, the desktop connected longest among those
that conduct takes it. Where none conduct, the oldest connected desktop
takes it. A named desktop that misses a line as it disconnects can recover
it once from the ten-minute event log after its old connection closes.
With no desktop connected, the first desktop to replay the missed events
takes the line, even when it has no row for the session. A conversation at rest takes
the line as its next turn, and one at work has it queued, as a message of
the user's would be. A terminal is typed it as one line while it is idle,
as a sent line is; while it is not, the window holds the plugin's newest
line for that session and types it once the terminal is idle, for an hour
at most. A newer line takes the place of one held. A session put away to
rest is resumed with the line, as a line of the user's would resume it,
but a plugin resumes 3 sessions an hour at most, however many it heard
from: each is an agent at work on the user's account. A conversation shows
a line waiting under a running turn as the plugin's, with Send now and
Take back; taken back, it is let go of, and nothing of it comes to the
composer. Nothing is told while the app is closed; a plugin that wants a
session to know what happened meanwhile tells it once it is back.

The plugin hears what came of the line, under its `id`:

```json
{
  "type": "told",
  "id": "t1",
  "session": "6f2a…",
  "outcome": "delivered"
}
```

- `delivered`: the session has the line, or was resumed with it.
- `held`: the terminal is busy and the line waits for it. A second `told`
  follows with `delivered` or `dropped`.
- `dropped`: a held line was not typed: a newer one took its place, or
  the terminal was not idle within the hour.
- `away`: the session is there but cannot take a line now. It is being
  reopened, is starting and did not come up, is held on another machine,
  or is put away while the plugin has resumed its 3 for the hour. The
  plugin may tell it again later.
- `gone`: the session is not one the plugin heard from, in the core's
  record and the window's, or will not come back. It ended, its row was closed, or the worktree it ran in is gone.
- `refused`: the line was not put to the session. It is empty, over its
  size, or begins as a command, it is past the plugin's rate, or the
  session could not be written to.

## Sessions' own sections

A section can be for one session instead of the whole project. It names
the session by the harness's id:

```json
{
  "type": "section",
  "id": "pull-request",
  "title": "Pull request",
  "project": "/srv/orbit-api",
  "session": "6f2a…",
  "rows": []
}
```

The changes pane shows the project's sections and those of the session in
front. When the user moves to another session, its own sections show
instead, and those of the session left are kept for its return. A
session's section stands in for the project's section with the same id
while that session is shown. A session's section naming an id the session
events have not given lands nowhere.

When a session ends, its sections and its marks go, and the plugin need
send nothing.

The app sends nothing on its own for a session another one started. A
plugin that wants the starter to show its children's work reads
`startedBy` and sends sections and marks for the starter itself.

An action taken on a session's section carries the session's id:

```json
{
  "type": "action",
  "id": "a7",
  "section": "pull-request",
  "action": "open",
  "row": "pr-42",
  "input": {},
  "project": "/srv/orbit-api",
  "session": "6f2a…"
}
```

and on a project's section it carries none.

## Facts

A row can carry facts, up to eight, each a label with an optional text and
state, ok, busy, waiting or failed:

```json
{
  "id": "pr-42",
  "label": "#42 Retry with jitter",
  "detail": "3 of 4 checks",
  "state": "failed",
  "facts": [
    { "label": "lint", "text": "passed", "state": "ok" },
    { "label": "test", "text": "2 failed", "state": "failed" },
    { "label": "review", "text": "1 approval", "state": "waiting" }
  ]
}
```

A row with facts has a chevron and opens below itself to list them, each
with the same dot a row has. A click or Enter opens and closes it, Right
opens it, Left closes it; its default action is under the row's own
buttons. Several rows can be open at once, and a row stays open while the
plugin sends it again. An unknown state is drawn as none.

## Marks

A plugin can put one mark on a session's row: an icon, a count or a word,
and a state.

```json
{
  "type": "mark",
  "project": "/srv/orbit-api",
  "session": "6f2a…",
  "icon": "pull-request",
  "count": 2,
  "state": "failed",
  "label": "2 pull requests, 1 failing"
}
```

The icon is one of `pull-request`, `branch`, `issue`, `check`, `comment`,
`watch` or `dot`; any other is drawn as `dot`. `watch` is an eye, for a
plugin that keeps an eye on something for the session. The count is left
out below 1. A `word` of 16 characters at most, "watching" say, is drawn
beside the icon in place of the count; a longer one is left out. The
state tints the mark: ok and none stay the quiet colour of the row's
second line, busy a little darker, waiting the accent and failed the
colour of a deletion. The label is what hovering it says, the plugin's
name and the word or count without one.

A mark sits at the end of the row's second line, and a row with a mark and
nothing else to say grows that line for it. A row draws two marks at most:
the two that most want looking at, failed before waiting, waiting before
busy, and busy before ok or none. A mark belongs to the session's own project, whatever `project`
the plugin names. A new mark from the same plugin for the same session
replaces the last one. A mark with no icon
takes it away, and so does the plugin stopping or the session ending.

## Notifications

A plugin can say one line to the user.

```json
{
  "type": "notify",
  "project": "/srv/orbit-api",
  "text": "A review was asked of you on #42",
  "target": "pr/42"
}
```

A line that names a session, by the agent's id as `session`, is that
session's: it shows on the session's row, as a line from the agent's own
notify tool does, and is dropped when no running session answers to the id.
A line that names no session is the plugin's own, told as a session's
notification is, only while the app's window is not in front and only as
the settings allow: titled with the project and the plugin's name,
"orbit-api · The github plugin", so it never passes for a session's, with
the text as its body. The project must be one open in the app. The text is
one line of 120 characters at most, shown as plain text, with every
character that shows nothing or reorders others taken out; a text with
nothing left is dropped. A plugin gives three such lines a minute at most;
the rest are dropped. A newer line with the same target takes the place of
the last where the system allows.

A click on it brings the project forward and opens the plugin's page there,
and the page is handed the target, a string of 256 bytes at most, so it can
scroll to the row the line was about. A target over its size is dropped and
the page opens without one; a plugin with no page for the project opens
none.

## Answering the user

Only the computer where the user picked a command, took an action or
used the plugin's page opens the address, asks about the start or sends
the line. A named desktop can recover a missed reply once after its
old connection closes, within the original 30 seconds from the gesture
or 10 seconds from a palette pick. An anonymous connection loses the
reply when it closes. A tool call or a page update grants none of
these actions. A [tell](#telling-sessions) needs no gesture.

What the user does in a plugin goes to it with an id: an action, as its
`id`, and a message from the plugin's page that came of a click or a key
in the page, as its `id` too. Only the first message of a click or a key
carries one, so however many the page sends, one click is one id. A
message the page sent on its own carries no id. The app sees no clicks
inside a page, only that one came shortly before a message, so a message
within 5 seconds of the last that carried an id carries none, whatever was
clicked between, until the page sends one on its own or the user leaves
the page and comes back. A quick second click, on the same button or
another, then reaches the plugin without an id: the page can ask the user
to click again in a moment rather than do nothing. For 30 seconds after it
was sent, the plugin may answer that id once in each of three ways: open
one web address, ask to start one session, and send one line to a
session it started. A line that names no such id, one sent to another
plugin, one over 30 seconds old, or one of a kind that id has already
had, is dropped, and the plugin hears nothing of it. An id's right goes
when the plugin stops, as well.

### Web addresses

```json
{
  "type": "open_url",
  "project": "/srv/orbit-api",
  "answers": "9d1e…",
  "url": "https://github.com/acme/orbit-api/pull/42"
}
```

The address opens in the user's browser when it is `http` or `https`, at
most 2048 characters, with no whitespace. A line that names an action by
`action` in place of `answers` opens only while that action still waits
for its result.

### Starting a session

```json
{
  "type": "start",
  "answers": "9d1e…",
  "project": "/srv/orbit-api",
  "prompt": "Address the review on pull request 42.",
  "name": "Review of #42",
  "ref": "pr-42",
  "worktree": true,
  "purpose": "review",
  "agent": "Reviewer"
}
```

Nothing starts on this line alone. The app asks the user, every time, on
the same card a session's request to start one is put to them: it names
the plugin, shows the prompt whole, and offers this one session or none,
never an answer that stands for the next. A plugin has one card up or
waiting at a time: a start it asks for meanwhile is a no, and its cards
are taken down as no when it is turned off, removed or fails. The user picks
the agent the session works as, or none, and the harness and the model it
runs on there, the ones last chosen to begin with. An agent's own model and
effort come with it where it names a model on a harness the session can
run on in a conversation; a session in a terminal works as no agent. On a
yes the session starts in the project, in a worktree of its own when
`worktree` is true, with the prompt as its first message, told first to
work as the agent picked and reading only where the agent does. It appears
under its project, and the window stays on what the user was looking at.
A conversation shows that message as the plugin's. On a no nothing
starts, and the plugin is told nothing.

- `project` is a project open in the app.
- `prompt` is at most 8 KiB. One that begins with `/`, whatever the
  command, or with `!`, once the characters that draw nothing are passed
  over, is a command, not words, and the app asks nothing for it.
- `name` is the session's name until its harness gives it one, on one line
  and cut to 60 characters. A name another session has, or one that reads
  as the user's, is passed over.
- `ref` is a string of at most 256 bytes, which the app hands back on the
  session's lines to this plugin alone and shows to no one. A `ref` that is
  not a string, or a `worktree` that is not true or false, asks nothing.
- `purpose` says what the session is for. The one the app knows is
  `review`: the card then begins on the agent the user picked for the last
  review, none included, and keeps the pick on a yes. An agent picked
  that has since been deleted gives way to the plugin's `agent`. An agent
  installed for a project is kept by its name, so a review in any project
  begins on the installed agent of that name there. The pick is kept on a
  yes when the session runs in a terminal too, which works as no agent
  unless it is one that [runs as itself](settings.md#agents) on
  the terminal's harness, and the next review in a conversation begins on
  it. Any other value is
  no purpose.
- `agent` suggests the agent by its title, as listed in Settings, ignoring
  the case of A to Z: the user's own first, then those Chord ships, then
  those installed for the project. It is a suggestion the card begins on,
  never a choice made for the user, and a review's last pick stands over
  it. A title no agent has, or one past 256 bytes, is no agent.
- A prompt that holds a line of the note the app tells a session its agent
  with asks nothing, so only the user's pick makes a session work as an
  agent.

The plugin learns its session started from the session lines: the one
that carries its `ref`. The session is the plugin's from then on, under
every id it runs by: across a quit of the app, the plugin turned off and
on, and its process started again after it died. It stops being the
plugin's when the plugin is removed or added again. A plugin holds 300
sessions at most this way, and a start that begins one past that lets go
of the one that ran longest ago.

### Sending a line

```json
{
  "type": "send",
  "answers": "9d1e…",
  "session": "6f2a…",
  "text": "The reviewer asked for a test as well."
}
```

`session` names a session the plugin started, by any id the session lines
gave it. A session the user started, or another session or plugin did, is
sent nothing, and the plugin hears `gone`. `text` is at most 4 KiB.

The app puts the text to the session as the plugin's, shown as its words,
and brings the session on screen. A session put away to rest is resumed
with it. An integrated session is sent the text whole. A terminal is typed
it as one line, and only while it is idle: at rest after a turn, asking
nothing, and with nothing of the user's half written on its line. If that
ends while the line is being typed, the line stops short of its Enter. The
plugin hears what came of it:

```json
{
  "type": "sent",
  "answers": "9d1e…",
  "session": "6f2a…",
  "outcome": "delivered"
}
```

- `delivered`: the session has the line, or was resumed with it.
- `gone`: the session will not come back, or is not the plugin's. It
  ended, its row was closed, the worktree it ran in is gone, or the plugin
  did not start it.
- `refused`: the line was not put to the session. It begins with `/` or
  `!`; the terminal is not idle, or stopped being idle before the line's
  Enter; or the session is starting, being reopened, or could not be
  written to. The same line may be sent again later, in answer to
  something else the user does.

## Tools

A plugin's tools are listed on the tool server after the app's own and the
orchestrator's, each under the plugin's name, `github_pr`, `git_commit`, so
nothing collides with the app's or another plugin's. A call lands in the
request log as the app's own do; the core hands it to the plugin's process and
writes the plugin's answer where the tool server waits for it, so the agent
sees one server and one round trip. A plugin that does not answer within a
minute is reported to the agent as such, and the call is over.

A tool that changes nothing says so in the greeting with `"readOnly": true`
beside its name, description and input schema:

```json
{ "name": "watch", "description": "Watches a pull request.", "readOnly": true }
```

A plugin runs with the user's privileges already, so the app takes it at
its word. The tool is listed to the agent as read-only, the way the app's own
viewer tools are, and a Claude Code or Codex session in Chord runs it
without asking in every mode, plan mode included and whether the session
reads only or not, as
[the conversation view says](../integrated.md#the-mode-a-session-starts-in). A deny
rule of the user's own for it still holds. A tool that
says nothing, or anything but `true`, is one that may change things and is
asked about as the user's approval policy says. Once the plugin has greeted,
its row in the settings says how many of its tools only read: "2 tools of
which 1 only reads".

## Sections and actions

A plugin's sections are drawn as one fold under the tree, beside media and
processes, folded until it is asked for. The fold takes its title from the
section the plugin declared first and counts every section's rows. That
first section's rows sit on the fold itself; each further one is a group
inside it with a fold of its own, open or folded as the section says.

A section may carry a line of detail beside its title, the branch and how
far it stands from its remote, say. A row has a label, a line of detail, a
state, ok, busy, waiting or failed, drawn as the session dot is, and
actions. An action either runs at once or asks first: the plugin declares
the fields it needs, one or two, a line of text or a choice among named
options, and the app asks in a small dialog of its own. The dialog is
titled with the action's label and its button says Run, unless the
action gives `title`, 60 characters at most, and `run`, 24 at most; a
`help` line of 200 characters at most is said under the title. One over
its size is left out. A section can
carry actions of its own too, "Commit", "Pull". A folded header shows
nothing but View, which opens the plugin's page; the actions appear once it
is open, and a group's appear once the group is. The title and the detail
beside it keep their text, so the actions a narrow pane has no room for
are found under a "⋯" button at the end of the line. Enter on a row runs
its default action, or opens the row when it has facts; the other actions
show at the row's end on hover and under the cursor. The row's text ends
before them, in an ellipsis where it is cut, and they take half the row at
most, a long label ending in an ellipsis too. The row's second line is a
single line, and the row's tooltip holds both lines whole. The tree's cursor
walks a plugin's rows and its group lines as it walks the others.

![The git plugin's fold under the tree: the branch and its standing beside the title, a row per changed file, and the actions the pane has no room for under a menu.](../plugin-fold.png)

A section stands while it has rows, actions or a line of detail, so a
clean tree still shows the branch and what can be done to it, and goes
when it has none of the three.

## The view

A plugin's view is a page it sends, written out or read from a file in its
own directory, shown in the changes pane's viewer in a frame sandboxed as a presented page's is: scripts run,
but the frame has no origin, no storage and no way at the window or the
machine. It is held to the policy a presented page is, with no folder of
its own: a page loads nothing from the network or from files, and carries
its own scripts, styles, fonts and images, the last two as `data:` or
`blob:` addresses. A bridge passes a fixed set of messages between the frame and the
plugin, through the app: data from the plugin to the page, and from the
page a request to open a file at lines, to put text in the agent's prompt,
or a message for the plugin. The page reaches nothing else. A page opened
by a click on one of the plugin's notifications is handed its target, which
`window.workbench.onTarget(fn)` receives, even when the handler is set after the
target arrived. The frame is sized as [a presented page's](hooks.md#the-agents-tools)
is. The first
message the page sends of a click or a key in it reaches the plugin with
an id, so a button on the page can open an address, start a session or
send one a line, as an action can.

The page is told what is around it once it has loaded, and again whenever that changes. `window.workbench.context` holds the latest, and `window.workbench.onContext(fn)` receives each, the latest at once when the handler is set after it arrived:

```json
{
  "session": "the agent's id for the session on screen, or null",
  "scheme": "light",
  "look": "modern",
  "tokens": { "bg": "#f4f6f5", "ink": "...", "accent": "...", "mono": "...", "radius": "..." }
}
```

`session` is the session on screen while it is one of the page's project, and null otherwise; an id longer than 128 characters is told as null. `scheme` is `light` or `dark`, as the app paints it, and `look` is `modern` or `terminal`. `tokens` holds the theme's colours, fonts and radii by name: `bg`, `surface`, `surface-2`, `well`, `ink`, `ink-2`, `ink-3`, `rule`, `rule-strong`, `accent`, `accent-soft`, `add`, `del`, `mono`, `sans`, `radius` and `radius-sm`. A value longer than 200 characters is told as empty. The same tokens are set on the page's root as custom properties, `--workbench-bg`, `--workbench-ink` and so on, so a page's stylesheet can follow the theme with no script of its own.

`window.workbench.show(session)` asks to bring a session on screen, by the agent's id for it or the id of a conversation that went on to it. The app brings it only when the call is the first message of a click or a key in the page, as for a start or a send, only while the page's project is on screen, and only for a session of that project. Anything else is dropped, and the page is told nothing either way.

While the user has a background set, the app makes the page's `html` and `body` clear and gives the page the app's colour scheme, so the page is painted as the card it lies on, with the card's tint. The tokens are those of that card, where `surface-2` and `accent-soft` may be translucent. What the page paints on elements of its own stays, so a page lets the background through by leaving its ground to `body`, and writes its text in the `ink` tokens so it reads on either ground.

The view declares how much room it wants. Wide is the viewer as a file
opens it, beside the tree; full is the whole changes pane, the tree folded
away while the view shows, which is what a graph of the branch needs. The
layout's rules stand either way: the agent keeps its minimum, and a dragged
divider is remembered.

## Palette commands

A plugin can put commands in the command palette, beside the app's own:
the GitHub plugin's "Pull request overview", say. These are not the
`commands` above, which are shell commands a plugin hears; the manifest
calls these `palette`, and declares them by id, up to 8, each a plain
identifier as a tool's name is:

```toml
[[plugin]]
name = "github"
palette = ["overview"]
```

The manifest says which commands there can be, so the settings can say
what turning a plugin on adds. Whether one is there, and what it reads,
is up to the plugin, which sends its whole list for a project as a section
sends its rows, whenever it changes:

```json
{
  "type": "palette",
  "project": "/srv/orbit-api",
  "commands": [{ "id": "overview", "label": "Pull request overview" }]
}
```

A command the manifest does not declare is dropped, and so is one whose
label is unfit to show: a label is one line of at most 60 characters,
starting with a letter or a digit that is not lowercase, as the app's own
start with a capital, and one that is longer is dropped, not cut. A label
the plugin already gave another of its commands, compared without case, is
dropped too. A line for a project that is not open is dropped whole. An
empty list takes the plugin's commands out of that project, and they go
as well when the project closes, and when the plugin stops, is turned off
or is removed.

The palette lists a plugin's commands in its commands mode, `>` in go to,
after the app's, each marked with the plugin's name and found by its
label or that name. They are the commands of the project on screen, and
there are none while no project is. For a project on another machine they
are those of the plugins running there, as Projects on other machines
says. The label is drawn as text, never as markup. A label the app uses
for a command of its own, even one it offers only at times, or one that
starts with the words New session, is not listed, so a plugin cannot
stand in for the app. Labels are compared without case and with any run
of spaces read as one.

Picking one tells the plugin, with an id, and the session on screen when
it is one of the project's:

```json
{
  "type": "pick",
  "id": "p3",
  "command": "overview",
  "project": "/srv/orbit-api",
  "session": "6f2a…"
}
```

Every pick needs a `result` of the same id, as an action does, whatever
else the plugin does for it: one that opens a page or starts a session
and sends no result is said to have not answered. The plugin does what
the command is for with what it already can. The pick's id is one the
user gave, as an action's is, so the plugin may answer it with a web
address, a session to start or a line for a session, as under Answering
the user, before its result or after it, until the result is sent or the
10 seconds are up. To open its own page it sends its `view` again with
`"open": true`, which the viewer shows while that project is on screen.
A pick that opens an address sends it:

```json
{
  "type": "open_url",
  "project": "/srv/orbit-api",
  "answers": "p3",
  "url": "https://example.com/pulls/12"
}
```

and then says it is done:

```json
{ "type": "result", "id": "p3" }
```

A pick never holds the palette: it closes as the command is picked. What
goes wrong is said in the status bar, with the command's label, for a few
seconds more the longer it is, and on the plugin's sections for a while. A plugin
that is not running is said at once. One that stops or is turned off
before it answers, or sends no result within 10 seconds, is said then,
and so is the `error` of a result that carries one. Once a pick is said
to have not answered it is over: a result that comes later is dropped,
and the plugin can no longer open an address or start a session for it.

## Projects on other machines

A plugin runs where its project is. The daemon on another machine runs
the plugins turned on in that machine's own store, and those hear only
the projects open on that machine, with its paths. Their rows, pages,
marks, palette commands and web addresses come home the way everything
else from a remote does, with the host put back on the paths they name,
and what they run to find them out runs over there. A plugin turned on
here never hears of a project on another machine.

The settings in this window turn plugins on and off here only. A plugin
is turned on over there by Chord running on that machine, which shares
its store with the daemon; from this window, it cannot be yet.

## Writing one

A source can be a directory on the machine, added by path, with no clone,
so a plugin is written against the running app: turn it off and on again
in the settings, and the next process is the new one, built first when the
manifest says how. The
manifest is read afresh each time, so a tool or a section added to it
needs no more than that.

The `@elva-labs/workbench-plugin` package carries the protocol's types and
the loop, so a plugin in TypeScript is a manifest, a handler per tool,
section and action, and a line to run it.
