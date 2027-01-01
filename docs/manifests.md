# Adding a harness by manifest

Besides its three built-in harnesses, Chord runs a harness described by a
manifest: a TOML file that says in plain data what the harness is called,
the program that runs it, the arguments its terminal takes, and which of a
few shapes Chord already knows each of its other parts has. A manifest
never holds code, and adding one needs no build of Chord.

This page is for someone writing a manifest. It says where the file goes,
how Settings turns it on, every key the file may hold, and what a manifest
cannot say. [Grok Build](grok.md) is given as a whole manifest, and is the
worked example for everything here. [Harnesses](adapters.md) describes the
contract every harness keeps, built in or not.

## Where the file goes

Each harness is one file in the `harnesses` folder under Chord's own
folder, `~/.chord/harnesses`, on the machine that runs it. While it holds
no file, the Setup tab offers Show folder, which opens it, made first
where it is missing.

- The file is named after the harness's id with `.toml` after it, such as
  `grok.toml`. Files with any other extension are passed over.
- It is UTF-8 text, a byte order mark allowed, and at most 64 KiB.
- It is read strictly. A key Chord does not know, a value of the wrong
  kind, an empty string value, a placeholder a template does not take, or a
  shape Chord does not speak is an error that says what is wrong, and the
  file adds no harness. Text that is not TOML names the line.
- An id one of the built-in harnesses has, `claude-code`, `codex` or
  `antigravity`, is refused, and so is an id two files give: neither of
  them adds a harness.

The harnesses a machine offers are the built-in ones first, then each
manifest harness that is on, in the order of their files' names.

With a [Chord account](reference/settings.md#chord-account) that syncs
agents and preferences, the files in the folder sync to your other
machines, each arriving off: see [through the account](#through-the-account).

The least a manifest holds is the harness's id, product, program and
guide, and a `[terminal]` table, which may be empty. This one,
`kestrel.toml`, gives a harness that runs in a terminal only, starts the
program alone, and is not resumed, not heard and given no model:

```toml
id = "kestrel"
product = "Kestrel Code"
binary = "kestrel"
docs = "https://kestrel.example/docs"

[terminal]
new = []
```

## Turning it on

A manifest names a program Chord runs with your rights, so every file is
off until you turn it on. Settings lists the files under Added harnesses
in the Setup tab, which reads the folder each time the tab opens and again
on Check again. This refreshes the list. Turning on a
file approves the version you see. Edits made outside Chord do not change
the running adapter until you restart Chord.

A file that reads shows the product's name and program, what it can do in
one line, and each command or file write you approve by turning it on.
Once Chord runs it, the row also says whether the program is on the PATH, and
its version:

| Line | What it shows |
| --- | --- |
| In Chord | The command a conversation runs. |
| In a terminal | The command a new terminal session runs. |
| Resume | The command a terminal session is resumed with. |
| Model, Effort, Mode, Prompt | The arguments a start adds for each, with the placeholder in place of the value. |
| Version | The command the setup checks run for the version. |
| Sign in, Sign in (browser), Status | The sign-in commands. |
| Hooks file | The file in each project Chord writes the hooks into. |
| Env | What a conversation sets in the environment, as `KEY=value`. |

Version and Sign in always show, the sign-in as the program alone where
the file gives no arguments. Every other line shows only where the
manifest gives what it shows. An argument with a space, a quote or a
backslash in it is shown in double quotes, so that what is shown cannot
read differently from what runs.

A file that does not read shows why and has no switch. The reason puts the
key it is about in code, such as "`conversation.protocol` is `grpc`, which
Chord does not speak; it takes `acp`."

A file that is off and whose program is not on this machine's PATH says
"Not on this machine" and has no switch, since there is nothing here to
turn on: install the program, then choose Check again. Chord refuses to
turn such a file on, whatever asks it to. The PATH is only searched; the
program is not run. A file that is already on keeps its switch, so it can
be turned off, and says its program is not on the PATH.

The switch is kept apart from the file, in `harness-switches.json` under
Chord's own folder, outside the harnesses folder, so that a file arriving
in the folder never turns itself on. It holds the harness's id and the
SHA-256 of the file's bytes as the Setup tab listed them. Turning a file on
gives that hash back: if the file changed between the listing and the
click, the switch is refused with "the file changed; check it again", and
the list is read afresh to show what the file holds now.

Turning a file on through Chord makes it available at once, with the same
version and sign-in checks as at startup. Settings, New session and the
start tool use the updated list. Running sessions keep their adapters.
An approved change, switch off or removal applies at once when no session
uses the harness. Otherwise it applies automatically when its sessions end,
and the card says so. Taking back a save restores its previous version at
once only when that exact version was already approved in the running
Chord. Otherwise the restored file waits until Chord starts again.

Changing a manifest or its switches file outside Chord waits until Chord
starts again. A file arriving through account sync is off and has no
approval question; it needs the owner's explicit approval in Settings.
Sync changes and removals also leave the running registry alone.

Reading the list runs a version command only when the file exactly matches
the version loaded in the running Chord. A different file with a switch
written outside Chord is shown as changed and only searched for on the PATH. Setup checks,
detection and reads of past conversations use the loaded version. The status
command after a browser sign-in uses the version that began that sign-in.

### Changing the file

A switch holds the file's bytes. Editing an approved file makes its stored
approval invalid. The loaded version remains available until Chord starts
again or the owner approves a change through Chord. When the file differs
from the loaded version, the card labels the running commands separately
from the outside file's commands.

A file that does not read shows its filename and error. It leaves that
file's loaded entry alone. It never blocks an approved change to another
file, including switching it off or removing it.

Copying a newer manifest over an old one is an external change. Check its
commands in Settings and turn it on to approve it for the running Chord.

### Removing a file

Each row in the Setup tab has Remove, which asks in the row first and says
what goes. It deletes the file from this machine's harnesses folder and
drops its switch, so the same bytes put back later are off. Like a switch,
it takes the file as it was listed: a file that changed since is left as
it is, with "the file changed; check it again", and the list is read
afresh. A link in the folder is left alone. A harness in use keeps its loaded adapter until its sessions end. Where the files
sync, Remove removes the file everywhere, and its ask says on how many
other machines.

### Through the account

With a Chord account, the files in this machine's folder sync through the
account under agents and preferences, encrypted like everything else that
syncs. Only the files sync, never the switches:

- A file is sent as its text when it reads without an error and its id is
  not a built-in harness's. A file that does not read, such as one half
  edited, is not sent, and is not written over by what arrives either:
  the other machines keep its last text that read until it reads again.
- A file that arrives is written as `<id>.toml` in the folder, only for a
  name that is an id, at most 64 KiB, and only over the bytes that were
  there when it arrived, so an edit made here meanwhile is kept. It is
  off, and its row says which machine it came from.
- A change that arrives to a file that is on here turns it off as any
  change does, and says so in its row. A file that arrives is off even
  when its bytes are ones you turned on here before.
- Removing a file, with Remove or by hand, removes it on every machine and
  drops its switch on each, so the same bytes coming back later are off.
  A harness in use keeps its loaded adapter until its sessions end, and
  its row says where it was removed. A removal acts only when
  it opens with the account's key and is later than everything the machine
  holds of the file; any other disappearance keeps the file, as for any
  [synced thing](reference/settings.md#chord-account).
- Deleting the whole folder, or a folder that cannot be listed, removes
  nothing anywhere. Files that change afterwards on another machine arrive
  again, off.

A harness whose program is a shell or an interpreter, such as `sh`,
`bash`, `python`, `node` or `osascript`, or `env` starting one, runs the
arguments of its commands as code. Its row says so above the commands, so
read them with that in mind.

The machine a row names is a label. Any machine holding the account's key
can write any file and name itself as it likes, so the name is never a
reason to turn a file on: read the commands.

### What the switch guards against

The switch guards against a manifest that arrives on its own: from the
account, an archive, another program writing into the folder. Nothing that
arrives can turn itself on:

- The switches file is outside the folder and never syncs. The only change
  a sync makes to it is dropping a switch: a removed file's, and one left
  for the very bytes that arrive.
- A switch holds the hash of the exact bytes you turned on, on this
  machine. Any other bytes are off, a change that arrives to a file that
  is on included. Bytes you turned on before that arrive again, such as an
  older version or a file deleted here, are off too.
- Turning a file on takes the hash the row showed, so a file that changed
  between the listing and the click is refused.
- A file that is off runs nothing: listing it only searches the PATH for
  its program.
- A manifest's program is a plain name looked up on the PATH, never a
  path, and the variables that change which program runs are refused, so
  a file that arrives can only name a program already installed.

It does not guard against code already running as you, which could write
the switches file itself or turn a file on through the daemon's socket.
Such code can already run anything a manifest could. Nor does it guard
against turning on a file whose commands you have not read: one that came
from a machine holding the account's key runs what it says once on.

### On another machine

A remote machine's core offers the manifests approved on that machine.
Changes approved through Chord's daemon apply at once, or when their
sessions end. The account syncs only the folder of
the machine Chord runs on, not a remote's. The Setup tab lists and switches only
this machine's files, so a remote's manifest is turned on by editing that
machine's `harness-switches.json` by hand: its `on` table maps the
harness's id to the lowercase hex SHA-256 of the file's bytes, as
`shasum -a 256` prints it. A switch edited by hand waits until that
machine's Chord starts again. An older daemon that does not support live
changes also keeps approved changes pending until it restarts.

```json
{
  "on": {
    "grok": "<the file's SHA-256>"
  }
}
```

## The keys

Each section below lists the keys of one table, and what each does. A key
not listed is an error. A key whose value is a string may not be empty or
only spaces. A list
of arguments is a list of strings, each passed to the program as one
argument, with no shell between.

No argument, product, name or environment value may hold a hidden
character: a control character, or one that changes the direction or the
joins of the text around it without showing (U+061C, U+200B to U+200F,
U+2028 to U+202E, U+2060 to U+2069 and U+FEFF), since what Settings shows
would then differ from what runs.

### At the top

| Key | Required | What it does |
| --- | --- | --- |
| `id` | yes | The harness's id, which settings, sessions and accounts keep it by. Lowercase letters and digits in words joined by dashes, such as `grok` or `kestrel-code`, and the same as the file's name. |
| `product` | yes | The name of the product, as setup and sign-in words give it, such as "Grok Build". |
| `name` | no | The short name rows and menus use, such as "Grok". The product's name where left out. |
| `binary` | yes | The program's name on the login shell's PATH: letters, digits and `._+-`, not beginning with `-`. Never a path. Every command the harness runs starts with it. |
| `version` | no | The arguments that make the program print its version, `["--version"]` where left out. The setup checks run it, and read the first dotted number it prints where it ends with success; one that gives none within five seconds shows as Found, unless the manifest has a `version_pattern`. |
| `version_pattern` | no | A regular expression, up to 200 characters, that what the version command prints must match, such as `'^grok [0-9]+\.[0-9]+\.[0-9]+'`. It tells the program from another of the same name. The text matched is the command's standard output as a whole, with `\r\n` read as `\n` and the end trimmed, so `^` is the start of the output and `$` its end. Where the output does not match, or the command fails, the program is taken as not installed for this manifest, is never started, and Settings says the program found is a different one. A command that does not start or does not finish within five seconds leaves the program unchecked and not started, and the setup checks show it as not found; it is checked again the next time. Where left out, the program found by `binary` is taken as it is. An expression that does not compile is an error in the manifest, with its line. |
| `oldest` | no | The oldest version a conversation runs on, such as `"0.9.0"`. A conversation whose agent reports an older version as it starts ends there, saying to update. A terminal session starts all the same. |
| `dir_var` | no | The variable that names the harness's own folder, such as `GROK_HOME`. With it, a [harness account](reference/settings.md#accounts) can name a folder of its own for the harness, and a session under the account runs with the variable set to it. Without it, every session runs on the harness's own folder. It may not be `HOME`, nor any variable the [refused list](#variables-a-manifest-cannot-set) names. |
| `default_dir` | no | The harness's folder under the home when the variable is not set, such as `.grok`. A relative path of plain names, with no `..`. Where left out, a dot and the id: `.grok` for the id `grok`, and so on. |
| `install` | no | The command that installs the harness, shown to copy where Chord says how to install it. Chord never runs it. It is one command for every platform. |
| `docs` | yes | The link to the harness's own guide, shown beside the install command. |
| `efforts` | no | The reasoning efforts the harness takes, from least to most. Each is given once. |

### `[sign_in]`

The whole table may be left out. Each command runs the program with the
arguments given.

| Key | What it does |
| --- | --- |
| `terminal` | The arguments after the program that sign in at the program's own prompt, such as `["login"]`. Chord types the command into a terminal's shell when the user asks to sign in there. It is a list, never a shell line, and no argument may hold a quote, `%` or `!`. Each argument that holds more than plain characters is typed in single quotes for a POSIX shell, and in double quotes on Windows, where the terminal's shell is the command interpreter. Where left out, the command is the program alone. |
| `browser` | The arguments that sign in through the browser with no terminal, which signing an account in runs with the account's folder in `dir_var`. It runs until the user has signed in or given up, ten minutes at most. Where left out, the harness offers no such sign-in. |
| `status` | The arguments of a command that ends with success when the account is signed in, which Chord runs after a sign-in through the browser ends. |
| `page` | The words for the page a sign-in opens, such as "an xAI sign-in page". "a sign-in page" where left out. |

### `[terminal]`

Required: every harness can run in a terminal. Each key is a list of
arguments, with a placeholder Chord fills in.

| Key | Placeholder | What it does |
| --- | --- | --- |
| `new` | `{session}`, optional | The arguments a new session starts with. `[]`, which is also what it is where left out, starts the program alone. Where it names `{session}`, Chord chooses each session's id and gives it there; where it does not, the harness mints its own. |
| `resume` | `{session}`, required | The arguments that resume a session by its id. Without it, the harness's sessions are not resumed in a terminal. A harness that mints its own ids resumes only sessions whose id Chord was given: a conversation reopened in a terminal, and a past conversation its records list. A session it started in a terminal is not resumed, since Chord never learns that session's id. |
| `mode` | `{mode}`, required | The arguments that start a session in a [mode](#modes), given the mode's id. |
| `model` | `{model}`, required | The arguments that start a session on a model, given one of the [models](#models)' ids. |
| `effort` | `{effort}`, required | The arguments that start a session at an effort, given one of the `efforts`. It needs `efforts` to list at least one. |
| `prompt` | `{prompt}`, required | The arguments that give a session its first prompt. Without it, a start that has a first prompt is refused, saying the harness takes none on its command line. |

A placeholder may stand inside an argument, as in `--effort={effort}`. A
template that does not name its placeholder, or names another, is an
error.

A start's command is the program, then the arguments of `new` or `resume`,
then those of `mode`, `model`, `effort` and `prompt` in that order, each
only where the start has the value and the manifest the template:

- A mode is given only where the session starts in one of the modes
  marked `startable`; a mode the manifest does not start in is refused.
- A model is given only where it is one of `[[models]]`, and an effort only
  where it is one of `efforts`. Any other is left off the command line,
  and the session runs on the program's own.
- A value that would make an argument begin with `-`, and so be read as an
  option, is refused, unless the template has `--` before it. Put `--`
  before `{prompt}` where the program reads a first word as a subcommand,
  as Grok Build does.
- An id given for `{session}` is letters, digits and `._:-`, beginning
  with a letter, a digit or `_`, and at most 200 characters; a start with
  any other is refused.

The session is named to Chord's tools in its environment, as for every
harness.

### `[conversation]`

Where it is given, the harness can also run as a [session in
Chord](integrated.md), driven in messages over the Agent Client Protocol
(ACP), with the conversation drawn by the window.

| Key | What it does |
| --- | --- |
| `protocol` | Required, and `"acp"`, the only protocol a manifest speaks. |
| `args` | The arguments that start the program speaking ACP on its standard input and output, such as `["agent", "stdio"]`. `[]`, the program alone, where left out. Settings shows them as the In Chord command. |
| `busy` | What a message sent while a turn runs does: `"interrupts"`, which ends the turn and sends the message, or `"steers"`, which puts it into the running turn. `"interrupts"` where left out. |
| `compact` | The command that asks a conversation to compact, such as `"/compact"`. With it, Chord can ask a conversation to compact. |
| `config_paths` | Optional list of files or directories that configure the agent, such as `["agent.json", ".agent"]`. Use literal project-relative paths with forward slashes. With Chord permission modes, changes to these paths and their contents require approval. Plan refuses changes. OpenCode also protects its own configuration and plugin directories. |
| `reads_only_mode` | The id of one of the [modes](#modes) that never edits the project. A session that is to read only is put in it, and back again after. Where left out, reading only is held by refusing every edit the agent asks about, which holds only in a mode where the agent asks before each edit. |
| `modes` | `false` for an agent that offers no modes over ACP. See below. `true` where left out. |
| `env` | A table of variables set for every conversation and every read of the records, such as `{ GROK_CLAUDE_HOOKS_ENABLED = "false" }`. Each key is a variable's name, and none may be one the [refused list](#variables-a-manifest-cannot-set) names. The values are shown in Settings. |

A harness with a conversation mints its own ids, as an ACP agent does, so
`terminal.new` may not name `{session}`.

The conversation uses what the agent advertises as it starts: it resumes
or loads a conversation by id where the agent offers either, and lists its
slash commands as the agent gives them.

[Chord permission modes](integrated.md#chord-permission-modes) control
how Chord answers requests. The agent stays in the manifest's
`asks_first` mode, except that Plan uses `reads_only_mode` when supplied.
Chord checks the native mode before sending work, including on resume.
An older host without these controls uses the agent's native modes.

#### What OpenCode sends to Chord

The name of a mode does not set the agent's permissions. With OpenCode
1.19.6, setting only `edit` and `bash` to `ask` lets the agent read project
files without asking Chord, even in Ask first. Reading outside the
project can first trigger a separate directory request. OpenCode can also
delegate a task without asking. A native mode that denies edits and shell
commands can still read files and delegate tasks. The `general` subagent
can run shell commands and write files without asking Chord, even when
the parent asks before each command. A delegated agent can also wait for
directory access without sending the request to Chord, leaving the
conversation waiting without an approval card.

OpenCode can write an approved change itself. Chord declines requests
to write files on the agent's behalf. That reply does not revoke the
permission already given for the edit.

Set `read`, `external_directory`, `edit` and `bash` to `ask` in the
OpenCode agent that the manifest marks as `asks_first`. Check the
permissions of the read-only agent too.

These four settings do not cover the tools of MCP servers. OpenCode runs
those without asking, in every Chord permission mode, unless one of its
permission rules says otherwise. To be asked, add a rule for each server
to the same agent: the server's name followed by `_*`. In the name, put
`_` for each character other than `A` to `Z`, `a` to `z`, `0` to `9`, `_`
and `-`, as OpenCode does. A server named `café` becomes `caf_`, so its
rule is for `caf__*`. For a server named `github`:

```json
{ "permission": { "github_*": "ask" } }
```

Where several rules match a tool, OpenCode follows the last one. The
read-only agent needs a rule too, `"ask"` or `"deny"`.

Deny delegation through `task` unless the agents it can start have
suitable restrictions. Check other
tools, plugins, remembered grants and project overrides. Chord can only
answer requests the agent sends. Use filesystem and network restrictions
where the agent must stay within a boundary.

#### An agent that offers no modes

Some agents offer no modes over ACP at all. For such an agent, set
`modes = false` and hold the agent in the mode that asks first through its
own arguments, as Grok Build's manifest does with
`["--permission-mode", "default", "agent", "stdio"]`. The composer still offers all five
choices. Chord changes its replies without sending a mode change to the agent.

On a host with native controls only, the chip is disabled. Wider choices
fall back to the fixed mode with a notice. A narrower choice prevents
the conversation from starting.

`modes = false` cannot go with `reads_only_mode`, since the agent could not
be put in that mode. Without `modes = false`, an agent that offers no modes
ends every conversation that is to be in a named mode.

### Subagents and permissions

Chord can judge only requests the agent sends over ACP. An agent can
start a subagent without asking, even in Plan. OpenCode's `task` tool can
ask before starting a subagent, but its commands do not reach Chord for
approval. A subagent waiting for permission can stall the turn. Use Stop
to interrupt it.

To block delegation in OpenCode, set [`permission.task`](https://github.com/anomalyco/opencode/blob/v1.19.6/packages/web/src/content/docs/agents.mdx)
to `"deny"` in the active configuration. Check agent overrides too.

```json
{ "permission": { "task": "deny" } }
```

### Modes

Each `[[modes]]` table is one permission mode, in the order menus offer
them. A manifest with none has one: `default`, labelled Default, which
asks before anything changes.

| Key | What it does |
| --- | --- |
| `id` | Required. What the program calls it, given for `{mode}` and matched to the agent's modes over ACP. |
| `label` | What menus call it. The id where left out. |
| `description` | A line on what it lets a session do. |
| `standing` | Required. Where it stands on the scale every harness shares, from 0 for a mode that cannot edit, through 1 for one that asks before anything changes, to 5 for one that asks nothing. [Permission modes](adapters.md#permission-modes) says how the scale is used. |
| `startable` | Whether Chord starts a session in it and lets a session switch to it. `true` where left out. |
| `kept` | Whether a new session begins in it when it was the user's last choice. Where left out, true for a startable mode that stands from 1 to 4. A kept mode must stand from 1 to 4. |
| `asks_first` | Whether it is the mode a session begins in unless told otherwise. Exactly one mode says so, and it must be startable and kept. |

Ids are unique. Where more than one mode is startable, `terminal.mode` is
required, since a start could not otherwise say which. List only the modes
the program actually honours, with the standing it actually gives them:
the standing is what holds a session started by another to no more than
its starter allows.

### Models

Each `[[models]]` table is a model Chord offers for the harness, in menu
order. A manifest with none offers no model of its own, and sessions run on
the program's.

| Key | What it does |
| --- | --- |
| `id` | Required. The model's name as the program takes it, given for `{model}`. |
| `label` | What menus call it. The id where left out. |

Ids are unique. Models need `terminal.model`. A manifest's models carry no
capability tier.

### `[hooks]`

Where it is given, Chord installs hooks into the file it names in each
project that has the hooks on, which is how Chord hears a terminal
session's turns begin, end, fail and ask. Only one shape is spoken: the
file is JSON whose `hooks` key maps an event's name to entries of
commands, and each command reads the event as JSON on its standard input,
with `session_id` and `hook_event_name` in it, as Claude Code's hooks are.
[Hooks](reference/hooks.md#what-is-installed) describes what is written.

| Key | What it does |
| --- | --- |
| `shape` | Required, and `"claude"`. |
| `file` | Required. The file in a project the hooks go in, such as `".kestrel/hooks/chord.json"`: a relative path of plain names, with no `..`, ending in `.json`, whose first folder's name begins with a dot. It may not be in a folder a built-in harness keeps as its own, `.claude`, `.codex`, `.agents` or `.agent` among them, nor any file a built-in harness's hooks are written to, compared without regard to case. |
| `events` | Required. A table of the harness's names for the events: `prompt` for a prompt sent and `stop` for a turn ended, both required, and `failed` for a turn an error ended and `asks` for a permission asked, both optional. |
| `trust` | Left out, or `"none"`. Chord keeps no harness's trust of a folder for a manifest; see [what a manifest cannot say](#what-a-manifest-cannot-say). |

With hooks, the harness's turns in a terminal are heard, so another
session can start it and a workflow can name it. On Windows they are not,
since the commands are written for a POSIX shell.

### `[records]`

| Key | What it does |
| --- | --- |
| `from` | `"acp"` reads the harness's past conversations through its agent: the list of a project's past conversations with their titles by the agent's `session/list`, and what was said in one by `session/load`. It needs `[conversation]`. `"none"`, or a manifest with no `[records]`, reads none. |

Each read starts the agent, as its conversation would, asks and stops it,
so it is slower than reading files. A listing gives the agent five seconds
for each request and fifteen in all, and reads at most ten pages of a
project's conversations; loading one gives it thirty seconds. An agent
that does not advertise listing or loading has no past conversations or
history. A read under an account runs with the account's folder in
`dir_var`, so each account reads its own conversations.

Chord shows the pages it received. A failed start, failed request,
timeout or page limit leaves the reading incomplete for that project.
Only a complete listing from the same harness and login folder on the
same machine can confirm that a conversation is gone. Chord keeps the
permission record when it cannot identify that login or when saved
records disagree about the harness. A final page
with no sessions confirms an empty list for that login alone. An older
remote host can supply rows without confirming completeness.

### `[limits]`

| Key | What it does |
| --- | --- |
| `from` | `"none"`, the only value: a manifest harness's usage limits are not read. The table may be left out. |

### Variables a manifest cannot set

`dir_var` and the keys of `conversation.env` may not be any variable that
changes which program runs, what a program loads as it starts, or the
shell it runs under, since the command approved would then run something
else. Names are compared without regard to case, and a name ending in `*`
stands for every name that begins with what comes before it:

`PATH`, `PATHEXT`, `COMSPEC`, `HOME`, `USERPROFILE`, `SHELL`, `ENV`,
`BASH_ENV`, `BASH_FUNC_*`, `ZDOTDIR`, `PROMPT_COMMAND`, `IFS`, `LD_*`,
`DYLD_*`, `NODE_OPTIONS`, `NODE_PATH`, `ELECTRON_RUN_AS_NODE`,
`PYTHONPATH`, `PYTHONSTARTUP`, `PYTHONHOME`, `PYTHONUSERBASE`, `PERL5LIB`,
`PERL5OPT`, `PERLLIB`, `PERL5DB`, `RUBYOPT`, `RUBYLIB`, `GEM_HOME`,
`GEM_PATH`, `LUA_PATH*`, `LUA_CPATH*`, `LUA_INIT*`, `CLASSPATH`,
`JAVA_TOOL_OPTIONS`, `_JAVA_OPTIONS`, `JDK_JAVA_OPTIONS`, `GIT_*`,
`EDITOR`, `VISUAL`, `PAGER`, `BROWSER`, `SSH_ASKPASS` and `SUDO_ASKPASS`.

The list is a second guard. The first is that Settings shows every value
`env` sets, so read them before turning a file on.

## What the harness can do

Chord derives the harness's [capabilities](adapters.md#what-a-harness-can-do)
from what the manifest fills in, and sets every other one off:

| Capability | Where it comes from |
| --- | --- |
| `resumable` | `terminal.resume` is given. |
| `mintsOwnId` | `terminal.new` does not name `{session}`. |
| `integrated`, `acp`, `commands` | `[conversation]` is given. |
| `compactsWhenAsked` | `conversation.compact` is given. |
| `sendNow` | `conversation.busy`. |
| `titles` | `records.from` is `"acp"`. |
| `heard` | `[hooks]` is given, off Windows. |
| `terminalEffort` | `terminal.effort` is given. |

The Setup tab sums these up in the row's last line: whether the harness
runs in Chord or in a terminal only, and whether Chord hears its turns end
so that workflows can use it.

## What a manifest cannot say

A manifest gives a harness a terminal, a conversation over ACP, a choice of
model, effort and mode, turn ends heard where its hooks are shaped as
Claude Code's, and past conversations read through ACP. Everything richer
is code, in a built-in harness. A manifest cannot:

- Give a session Chord's tool server. A conversation is offered no tool
  server, and the hooks point the program's configuration at none.
- Keep a harness's own trust of a folder, as Codex's hook hashes and
  Antigravity CLI's trusted folders are kept. A harness that runs a
  project's hooks only in a folder it trusts is not heard, and `hooks.trust`
  takes no other value than `"none"`.
- Read records from the harness's own files, so its past conversations come
  only from its agent, and nothing judges whether a conversation that rested
  cold and large goes on from its notes. Its conversations cannot go back,
  and none is held at a point.
- Learn the id of a terminal session whose harness mints its own, which a
  built-in harness does by watching its records or a file its hooks write.
- Read usage limits, profiles or installed agents, or carry a conversation
  to another machine.
- Give a figure the harness compacts at, a goal of its own, or a reader of
  its subagents.
- Set variables for a terminal session: `conversation.env` reaches only
  conversations and reads of the records.

A harness that needs any of these is a built-in one; [adding a built-in
harness](adapters.md#adding-a-built-in-harness) says how.

## A worked example

[Grok Build](grok.md) gives a whole manifest, with comments, for xAI's
coding agent. It shows a terminal that mints its own ids and resumes with
`-r` the conversations Chord knows the id of, a prompt after `--`, an agent held in its asks-first mode by its own
arguments with `modes = false`, an `env` that keeps the agent from running
another harness's hooks, records read through ACP, and only the three modes
Grok's terminal honours. The page also says what to know before turning
it on.
