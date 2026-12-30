# Hooks

Each harness can run commands of the user's at points in a session: when a
tool finishes, when a prompt is sent, when a turn ends, when permission is
asked. The app can install a few of its own, chosen once in the settings for
every project, with a word for any project that should go the other way.
Each project is brought to that choice as it is opened. A fresh install has
them on; a setup from before the choice keeps them off until asked, since
they write into the project's own harness configuration. Such a setup is
told once, in an offer over the agent pane, what turning them on gives. Turn
on there turns them on for every project, as the settings do; the offer goes
for good on Not now or once hooks are turned on anywhere.

The projects the window opens with are checked together: the machine here
is asked once whether its daemon is in place, and each account's harness state
is read once for all of its projects. The projects on another machine are
checked once they have all arrived, in a single request to that machine, so
local projects never wait on a remote one. A project opened later is checked
on its own. Installs and removals made by one app or daemon take turns
writing the harnesses' per-project state, so several at once keep every
project's entry; two programs writing that state at the same moment, such
as two computers connected to one machine, do not take turns.

## What is installed

For Claude Code, entries in the project's `.claude/settings.local.json`:
one after every tool use, which writes what the agent just did to a file
the changes pane watches, and one each for prompt submitted, stop and
notification, which append what the agent reported to a session log under
the app's own directory in the user's home. Where the Claude Code the
machine runs says it is version 2.1.78 or later, a fourth reports a turn
that an error ended, a usage limit among them, in place of the stop. An
older Claude Code does not know that event and ignores a settings file
that names one whole, the user's own permissions with it, so it is not
given the entry; one whose version cannot be read is taken for an older
one. A project whose settings lack one of these entries reads as not
having the hooks, so the next install adds what is missing and leaves the
rest as they are.

For Codex, entries in the project's `.codex/hooks.json` for prompt
submitted, stop and permission request, appending to the same log.

Codex runs a project's hook only once the user has trusted it, which its
`/hooks` review records in the account's `config.toml` as a hash of the
hook under a key naming the hooks file's path, the event and the hook's
place in the file. Installing writes that record for each hook Chord wrote,
in the Codex config of every account whose Codex home is there, for the
project and for each worktree that gets the hooks. Only an entry exactly as
Chord writes it is trusted: the user's own hooks, and Chord's command with
anything the user added to it, keep whatever trust the user gave them. A
hooks file a worktree's checkout tracks is not trusted at all, and Chord
never turns Codex's hook trust off to run its hooks. Where an account's
config lacks the trust of one of Chord's hooks, the status says the hooks
are untrusted, and out of date, so the next install writes it. A config
Chord cannot change, one that is not TOML or keeps its hooks in an inline
table, is left as it is while the rest of the install goes on, and the
install's error names it and says Codex will not run the hooks until they
are trusted. One of Chord's hooks the user changed also leaves the status
untrusted until the user trusts it as it now stands in `/hooks`, though not
out of date, since no install trusts it. A change to the config that
another program makes while Chord writes it is kept: Chord reads the file
again before putting its own version in place, and starts over once if it
changed. When a worktree is removed, the trust of its hooks goes from every
account's config.

Codex knows a hook by its place in the file, so taking Chord's hooks out
moves any of the user's own hooks that came after them up one place, and
Codex holds those as changed, and does not run them, until the user trusts
them again in `/hooks`. Installing only adds at the end and moves none.

For Antigravity CLI, which reads hooks only from a global file, a set
named `chord` in `~/.gemini/config/hooks.json`, and in the same file under
each account's home that has been signed in or had a session started under
it, since an account is a home of its own on macOS, written while any
project has the hooks and taken out of
each once none has: one when a new conversation
gets its first prompt, which logs it, notes the conversation's id and
gives a session under a workflow its instructions; one before each call
of the model, whose first of a turn is the prompt; and one at a turn's
end, which says whether an error ended it and, where the daemon is on the
machine, asks whether a team's approval holds the stop. Where the daemon is
on the machine, two more run before a tool: one approves the calls of
Chord's tools that run without asking, and one denies a held push or
pull request with the approval's reason. The command check also runs in
Antigravity CLI conversations. Subagent hooks, which carry a `rootConversationId` different
from their own `conversationId`, are left aside: a subagent's start does
not record its id or take the workflow's instructions, its model calls and
stop do not count against the root conversation's row, and its stop is not
held by a team's approval. Every command does nothing for a session Chord did not
start, and prints nothing but those answers, since `agy` takes any output
before a tool as its decision. Every other key of the file stays as it was.
Nothing is installed on Windows.

For a harness [added by a manifest](manifests.md#hooks) with hooks, entries
in the one file in the project the manifest names, written as Claude Code
writes its own: one each for the events the manifest names as a prompt and
a stop, and as a failed turn and a permission request where it names them,
appending to the same log. Each command reads the event as JSON on its
stdin, with `session_id` and `hook_event_name` in it. Where the daemon is on
the machine and the manifest's prompt event is `UserPromptSubmit`, Claude
Code's own name for it, the prompt also gets the entry that runs the daemon,
described below. Nothing else is installed for such a harness: no tool
server is pointed at, no trust is given, and no other file is touched. On
Windows its turns are not taken as heard, since the commands are written
for a POSIX shell.

Each harness's adapter says what is installed for it, as
[harnesses](adapters.md#hooks-and-the-tool-server) describes; a harness it
gives nothing to install for has no hooks.

Where the daemon is on the machine, Claude Code's and Codex's files also
get a second entry for prompt submitted, which runs the daemon to ask
Chord what the agent is told of the sessions it started, and prints it for
the agent with the user's message; see
[orchestrator](orchestrator.md#when-the-user-writes-to-it).
It asks only for an agent Chord started, whose environment names its
session or its role, so an agent run by hand in the project is not held up,
and only while a core on the machine that hands the window its calls says
it is there, which it does by rewriting a small file of its own every few
seconds: with the app closed, a remote machine disconnected, or an app that
does not answer the hook, the prompt goes on at once. It gives up after two
seconds. It never fails a prompt: a daemon that cannot ask, or one from a
version without it, says nothing. The entries already in place are left as
they are, so a session that started with them goes on as before, and the
next install adds the new one.

None of these files turns up in a diff or as untracked: installing adds
each harness's file to the repository's own exclude list, the one git
keeps outside the commits, under `.git/info/exclude`. Claude Code does the
same for its local settings file the first time it writes one; the app
does it in case it gets there first, and for the other files, which their
harnesses leave alone. The lines stay in the exclude list when the hooks
are turned off, where they do nothing.

A worktree Chord makes for a session is a checkout of its own, and
each harness reads its local settings from the directory it runs in, so the
project's files do not reach a session there. When the project has the
hooks, the worktree is given the same entries, and the same pointer to the
tool server, when it is made and again whenever a session starts or
resumes in it, so a worktree that lacks them gets them before its harness
starts. Turning the hooks on or off for the project does the same in each
of its worktrees at once. The lines the exclude list holds for the
project's own files cover the worktree's too, and no line is added for
them, so the worktree's checkout shows nothing new. A file the worktree's
checkout tracks is left as it is: a project that commits its Codex config
keeps it unchanged there, and Codex in that worktree has the hooks without
the tools. When the project has no hooks, nothing is written. A worktree
whose folder was deleted is left deleted, and one whose hooks cannot be
written is made all the same; a session there is read off its output.

A project that is a folder inside its repository gives its worktrees
nothing. Each of them is a checkout of the whole repository, with the
harness run at its top rather than in the project's folder, and files there
could be kept out of git's view only by lines that every checkout of the
repository reads, the main one included. A session in such a worktree is
read off its output.

## What they give

The changes pane hears the moment a tool finishes, and hears what the agent
did rather than inferring it from the filesystem. A session's row follows
the harness's own word for working, waiting and asking for permission, in
place of the reading off its output. [Sessions](reference/sessions.md#what-a-row-says) describes both.

The session log holds a line per event and is trimmed once it grows past
half a megabyte; nothing in it is needed after the window has seen it. A
line does not say which harness wrote it, so each harness's adapter says
which of its events is a prompt, a stop, a failed turn, a permission
request or a wait, and a line whose event none of them names is passed
over.

## The agent's tools

Chord installs the daemon alongside the hooks. It offers the agent tools
over MCP. The first, `show`, is the pattern for the rest. Called with a file, a range of lines and a note, it opens the
file in the changes pane's viewer, scrolled to the lines with them highlighted
and the note above, in the project the agent runs in, brought forward if it
was not on screen. The daemon tells the agent when to reach for it as it
connects. It asks Claude Code to open the relevant lines when the user
asks where something is or the answer points to a place in a file.

Chord asks Codex to use prose for routine work, progress, status, summaries
and questions. Mentioning a file or describing edits alone calls for
neither opening the viewer nor pasting code or diffs. Codex is asked to
use `show` when the user asks to see or locate code, `diff` when they ask
to see changes and `present` for visuals and documents they ask to see
or have made for them. Otherwise it should show only what the user needs
to see to make a concrete decision, before asking the related question.
These instructions guide the agent. The viewer still opens when called.

Claude Code is
pointed at the server in its own per-project state, the state file of
every account in the settings as well as the harness's own, so a session
under any of them has the tools; Codex in the project's
`.codex/config.toml`, kept out of the repository like the hooks file;
Antigravity CLI in `~/.gemini/config/mcp_config.json`, and the same file
under each account's home that is signed in or has had a session started
under it, with no limit on how long a call may
take, since `agy` gives up after three minutes and a
wait lasts up to half an hour. Such
a file is the harness's own: the core changes its one entry and writes the
rest back as it found it, comments, headers, dotted keys, inline tables,
line breaks and a byte order mark included, and one it cannot parse or
whose servers are not a table it leaves alone rather than replaces.

A session drawn as a conversation can also call `present_app` to show a
[self-contained MCP app](integrated.md#self-contained-views) directly in the conversation.
The harness decides when to ask permission for this call.

The entry lets some of the server's own tools run without asking, each by
a line of its own, `tools.notify.approval_mode = "approve"`:

- `notify`, which puts one line of text on the session's row
- `needs_user`, which says what the agent needs from the user to go on
- `name`, which a session drawn as a conversation calls once to name its
  row, offered to such a session only (see
  [names](reference/sessions.md#names));
- `note` and `notes`, which keep and read the session's own notes;
- `selection`, which says what the user has open in the viewer and which
  lines are highlighted;
- `show`, `diff` and `present`, which change only what the viewer shows. A
  drawn Markdown document loads an image from the web only when the user
  clicks to load it, under the viewer's own rules for what a drawn file may
  load. A diagram in it or of its own is laid out in a frame that can fetch
  nothing and shown as a picture; that frame's own navigation is not
  blocked by its policy, so this rests on a diagram's text not becoming
  markup or script there (see `present` below). The three
  are marked read-only in the tool list, so Claude Code runs them
  alongside an open question and in plan mode;
- `sessions`, `read` and `wait`, which list, read and wait on the
  sessions the caller started and no others;
- `projects`, which lists the open projects' paths and names;
- `settings`, which reads Chord's settings;
- `settings_change`, `theme_save`, `styles_write` and `harness_save`, for
  which the window shows the change and asks the user every time before
  making it.
- `secret_ask`, for which the window asks the user for a secret, whose
  answer is only whether it was given (see
  [secrets](reference/sessions.md#secrets)).
- `plan`, `gate_add`, `keep`, `hand_over`, `verdict` and `gates`, which write and read
  the [team's run](teams.md#the-runs-tools) the caller is in, listed only
  to the run's sessions.

Claude Code's entry has no such setting, so the same tools are given to it as allow rules on its command line, `--allowedTools mcp__chord__notify` and the rest, at each start and resume, in a terminal and in a conversation, on this machine and on another. They are given only where the server named `chord` is Chord's own, attached to the session or named in Claude Code's configuration for the folder, since elsewhere a server of the project's own may go by that name. With them the tools run without asking in every mode but Plan, which refuses them, rule or not. A rule of the user's own that asks for or denies one of them still wins, and a conversation that reads only still puts to the user those of them that change something outside it. Every other tool of the server asks as the session's mode and the user's rules say.

It says nothing for the server as a whole, so every other tool asks as
the user's approval policy says, with Codex's question, or in Auto review
the answer of Codex's reviewer, the only one before it acts, but for the
calls of a [team's lead](teams.md#what-a-run-holds) in Chord that it
answers itself:

- `terminal`, which types a command into a terminal for the user to run
  and moves the keyboard there;
- `start`, for which the window asks before the first session in
  another project unless the user let the caller start more there, and
  never before a resume; a start in the caller's own project on its harness
  and account, which begins in no more than the caller's mode, is not
  asked by the window where the window knows that mode, or the caller is a
  Codex terminal, unless a setting says to, so Codex's question, where its
  policy asks, is the only one before it (see
  [orchestrator](orchestrator.md#what-the-user-is-asked));
- the browser's tools, which act in sites signed into in Chord's
  browser, and `send` and `stop`;
- `take`, which makes a branch and a worktree in the caller's project
  with a session's work;
- `secret_run`, which runs a command with a secret the session holds, as
  a shell command is run;
- every plugin's tools, since a plugin's tool reaches the agent under the
  plugin's name and the tool's, which any plugin enabled under that name
  could publish;
- a tool the server gains later, until it is put on the list.

In Codex's Auto review, Codex's reviewer answers these calls in the
user's place. A session may then start another in its own project, on its
own harness and account, which begins in Auto review and may start more
the same way; act in Chord's browser in sites the user is signed into
there; send to and stop its own sessions; and type a command into a
terminal, which the user still has to run. The window's own questions,
such as the one before a first start in another project or under another
account, still come. A session in Chord sends these calls to the user
while it reads only or while Chord cannot confirm the [team's command
hook](teams.md#what-a-run-holds).

The entry says nothing of any other server or of the approval policy.

An entry for the server that lacks one of those lines reads as installed
but out of date when the project is checked. Where the project should
have the hooks, the install that follows adds the missing lines, in the
form the entry's tools are already written in, and leaves the rest of the
file as it was; where it should have none, they are taken away. An
approval of the user's own is kept: a tool's, and one for the whole
server, `default_tools_approval_mode`, of any value, which leaves the
entry as it is. A session in that project keeps them too, since the
server is named again on its command line with nothing of approval. A
Codex older than 0.117.0 does not know a tool's own approval and passes
over it, and there each call to Chord's tools asks.

A machine kind the app has no daemon build for gets the hooks without the
tool. An app run from the source uses the daemon built beside it.

What a session's agent asks to show is for that session. While the user is
looking at another session, the call waits on the agent's own rather than
opening over what the user is reading, and opens when they switch to it;
one viewer holds one thing, so only the agent's latest call is kept. This
goes for `diff`, `present`, `terminal` and the browser's `browser_open` as
well. A call from the session on screen opens at once, as does one from a
session the window does not know, an agent run in a terminal outside the
app, except that the browser's tab then belongs to the project it runs in,
and the terminal to the session or project on screen.

A reference the agent writes in its answer, `src/lib/a.ts:12`, opens the
same way on a click with the modifier a link takes, with nothing installed.

As it connects, the daemon also tells the agent that the user can run a
shell command themselves by sending `!` and the command, whose output then
comes to the agent as context, and that a command the agent wants the
user to run, such as a login, is written as `! ` and the command in a code
span or on a code block line of its own. A conversation offers such a
line a run mark, as [sessions](reference/sessions.md#sessions-in-chord) describes;
in a terminal, Claude Code's own `!` runs it.

![The agent answers where the retry delay is set and opens the file at the lines, with its note above them; the user selects three other lines, asks about them, and the agent reads the selection back before explaining.](tools-show.gif)

A second, `diff`, opens a file's changes in the viewer the same way, with
a note above, for when the agent points at what changed rather than at a
line: the changes since the last commit, or those of a commit or range it
names. A file in another session's worktree opens from that worktree. A
file with no change to show opens as it is, with a line saying so, and the
tool's answer tells the agent what the viewer was asked to show, and when
git ignores the file, that the viewer cannot show it, as the
[viewer](reference/layout.md#inside-the-viewer) describes.

The third tool, `present`, is for what the agent made or found to look at:
one or more images, PDFs, Markdown documents, HTML pages or Mermaid
diagrams, with a caption, each named by its path. The call opens in the changes pane's viewer,
where a file would: every file of it down the viewer under its name, an
image at width, a PDF in its own frame, a document rendered, a page in a
frame of its own that can run its scripts and load the files in its
folder but sends no request anywhere else, to the app, the machine or the
network, a diagram drawn, a mermaid fence in a document drawn too, the
caption in the bar above. Escape closes it as it
closes a file.

![The agent draws the request flow: a Mermaid diagram and a latency chart open in the viewer, one under the other, with the caption above and the call on the media list under the tree.](tools-present.gif)
A link in a document leads only to the web, an email or a place in the
document, and only one to the web opens, outside the app.
A document draws a subset of the HTML GitHub draws in a README: an image
at its size, a paragraph, block or heading aligned, a link, a line
break, a rule, details that fold open, keys, subscript and superscript,
bold, italics, code, and a picture with a source for a light and a dark
colour scheme. An image's size is a whole number of pixels or a
percentage, and no image is drawn wider than the document. An image
there loads only from where one written in Markdown may: an address on
the web, an image written into the document itself, or a file of the
document's own project, named by its path from the document. An image
from the web is not fetched until the user asks for it, since a document
can carry data out in an image's address: in its place the document says
an image from that host was not loaded, shows the address in full, and
offers Load. A loaded image is fetched by the app, not the window, and
drawn from what came back; one that is not an image, is larger than 8 MB
or could not be fetched shows as its text. The app judges where it
connects at each step of the fetch, redirects included, by the address
the host resolves to then. It never fetches from a link-local address, a
cloud's metadata service, or an address that routes nowhere, such as an
unspecified, broadcast, multicast or reserved one. It fetches from the
user's own machine and its private networks only when the address loaded
names them, as a dev server's screenshot does, and refuses a redirect from
a host on the internet into them. When it holds back more than one, a line above the document
names how many and the hosts they are from, with a count for each when
there are several, and offers Load all. A picture is held back and loaded
as one. What was loaded stays loaded, by address, while the document is
open in that view, also when it changes on disk and is drawn again, while
any new address waits; it is forgotten when the view shows another file,
when the document closes or when the app restarts. A Mermaid diagram, in a
document or a file of its own, is laid out in a frame of its own that
can fetch nothing from the network or from files, and is then shown in
the viewer as a picture, which loads nothing either. A diagram that names
an image or a style on the web is drawn without it. Being a picture, a
diagram's labels cannot be selected or found with Find, and a link in it
does not open. The window's own content security policy lets a frame
load only the documents the app serves for its frames, so none can
navigate itself to the web, and a diagram's text never becomes markup or
script in the frame: Mermaid draws labels as text, and the frame runs only
the scripts that carry its own nonce. An address with no scheme
that starts with two slashes, an absolute path, and any scheme but
`http`, `https` and `data:` images show as their text. Such a file
is drawn only when it is still inside the project once its links are
followed, is an image no larger than any file the viewer shows, and is
not hidden, though a document inside a hidden folder may draw the images
in that folder. Up to 64 such files are read, and up to 64 MB of them
drawn, an image counting each time it is drawn; past that, it and every
image of the project after it show as their text. A document outside a
project draws none, nor does one in a project that is the root of a disk
or holds the home folder, nor any when the home folder is not known. A
remote project's images are read on the remote. A picture draws its
images from the web or from the project, never both. A link or a text
style left open closes at the end of its block, and an element opened
inside a hundred others shows as its text. A tag that is not one of these, or that carries anything more than
they need, shows as the text it is, so a script, a style, a frame, a
form or an event handler never runs. What an agent says in a conversation
draws the same HTML, with fewer images, links only to the web and other
rules for what an element left open holds; see
[sessions](reference/sessions.md#sessions-in-chord). What was presented stays on the media
list of the session whose token the call names, or of the project when the
call names no session the window knows, a section under the file tree with a
divider to drag and a header that folds it away, one row per set of files
under its caption, to open again after a restart too. A session lasts as
long as its list: when a conversation goes on from its notes under a new
conversation id, the session lists what every conversation before it
presented as well, however many times it has gone on, and what it presents
next joins the same list. A presentation keeps the session token so it
stays with the session across gaps in the conversation history, even
when the conversation id is not yet known. Past a thousand items in all,
the oldest items outside open sessions are removed until a thousand
remain or every remaining item belongs to an open session. The same files
presented again take their row to the top with the new caption rather than
adding one, so a document the agent and the user work on over many turns
is one row, and what the row opens is the files as they are now: the
viewer reads them again on every call and whenever one of them changes on
disk, wherever it is, a scratchpad as much as the tree, and redraws only
what differs. The rows are the file
tree's to walk: the arrows run off the end of the tree onto them, Enter
opens a call, and Left and Right fold and unfold the section as they close
and open a folder.

Files are read where the agent runs, a remote included, up to eight
megabytes each. Video is not among the kinds taken yet.

A file presented from outside the project's own checkout, a temp folder's or
a worktree's say, also has a copy kept in `~/.chord/media`, on the machine
the file is on. A worktree is outside the checkout wherever it is, inside
the project folder too. The file itself is shown as long as it is there, and
the copy once it is gone. Presenting the file again makes the copy again,
and the copy goes when its row goes. A file in the checkout has no copy. A
page's copy takes with it the files in its folder that the page and its
stylesheets name outright, of the kinds a page may load, up to 64 of them
and 16 MB in all; what a script works out as it runs is not copied, and is
listed under the copy as not loaded. Where the viewer shows a copy, the
file's name is followed by "kept copy".

The copies on a machine take no more than 512 MB together. When a new one
takes them past that, the oldest go, all that one call kept at a time, never
those just made.

A file that is gone with no copy left comes off its row, and a row left with
no file leaves the list. The list looks for this when it changes, when the
tree or a shown file is read again and when the viewer fails to find a file,
and asks a second time two seconds later, so a file being written anew
stays. A file that cannot be asked about stays: one its permissions hide,
one on a drive or volume that is not mounted, and one on a remote host that
cannot be reached or whose Chord is too old to say. A viewer showing a file
that has gone stays open and says "This file is gone" under its name.

An HTML page runs its scripts inside two sandboxed frames. It has no
origin, storage, forms or popups and cannot navigate its frame or anything
above it. A content security policy blocks network requests for scripts,
images, stylesheets and fonts, as well as requests made by scripts.

Chord removes WebRTC connection constructors when a subframe document
starts, including in frames the page creates. Some webviews skip the
initial empty document. Where the browser enforces Trusted Types, Chord
blocks JavaScript URLs from running there. On engines that skip both
protections, that document may still have access to WebRTC.

On macOS and Linux, Chord waits for WebKit to install a rule blocking
HTTP and HTTPS in child frames before serving the page. Chord tries
twice, allowing ten seconds each time. If both attempts fail, Chord
shows an error and keeps frames disabled until restart.

The rule covers preconnect hints on WebKit versions that check them against content
rules. On Windows, WebView2 can still open a connection when a page
asks it to preconnect. Its request filter handles HTTP requests, and
a speculative connection can open without sending one.

Chord asks the browser to skip DNS prefetching. A browser can ignore
that request. A script can put information it can read into a host name,
including the page's text, how its files draw and the scripts it runs
after the user chooses Load anyhow. It cannot read the bytes of nearby
images, stylesheets, fonts, audio or video.

A script can keep the window busy. The desktop offers to
[stop the page and reload the window](reference/sessions.md#when-a-page-stops-answering)
when the window stops answering.

The frame is as tall as the page and follows it as the page grows or
shrinks, from 120 pixels up to what the pane can show at once. A taller
page scrolls inside its frame, so where one presented page ends and the
next begins is always in reach. A page laid out by the height of its
viewport, with a stage of `100vh` say, fills that height. The frame
follows the pane as it and the window are resized.

What a page may load is the files in its own folder and the folders under
it, named by a relative path: images, stylesheets, fonts, audio and video,
so screenshots the agent saved beside the page show in it. The app serves
them at an address of their own for each drawing of the page, named by a
token drawn at random rather than by the page's path, and reads each file
when the page asks for it, where the page is, a remote included: up to
eight megabytes each, audio and video a part at a time. Each drawing reads
four at a time, with a line of up to 2048 waiting behind them, which holds
a gallery of screenshots; a request past that is turned away at once, and
one page asking over and over keeps no other waiting.
The webview keeps what it was given while that drawing stands. A page is
drawn again, and asks afresh, whenever it changes and whenever it is
presented again, changed or not, so screenshots made again under the same
names show. A path that climbs above the folder or leaves it
by a symlink, a hidden file or one in a hidden folder, a file of any other
kind, and any file at all for a page that sits in the home directory or
above it are not served, and a page's scripts can read none of the bytes
of the images, stylesheets, fonts, audio or video it loads.

What the page names and cannot load is listed under it with the reason,
named by its path in the page's folder or, anywhere else, by its host
alone, so nothing the page writes reads as the app speaking; an address
that does not parse is not listed. An image among those is drawn over with
that name and that it did not load. Why a file did not load, which only
the files' machine can say, is in the list alone, after Load anyhow too: a
script in the page could ask about any name, and the list is out of its
reach. A link to
a picture, a film or a sound in the folder opens it over the window when
the user clicks it, and Escape or a click puts it away; a link anywhere
else goes nowhere and is listed.

When something on that list is an image, stylesheet, font, audio or video
file the page names above its folder, or a script file (`.js` or `.mjs`)
in its folder, or in a folder under it unless the page is at its project's
top or in none, and could be loaded, the list offers Load anyhow. The
button says how many files it loads and takes no click for a moment after
that number changes, so a file the page adds just then is seen before it
is loaded. A click draws the page again with those files loaded, for that
presentation alone, and a line under the page says it was loaded anyhow.
Nothing is remembered: presenting the page again, a change to it, or a
restart draws it as before, and nothing loads this way without the click.
It covers only the files the page's own HTML names by a relative path
where a page loads a file: `src` or `href` on a `link`, `script`, `img`,
`source`, `video` or `audio` tag, `srcset` on `img` or `source`, `poster`
on `video`, and `url()` or a stylesheet's `@import` in its `<style>`
elements and `style` attributes. A name in a comment does not count, and a
script's text is not looked into. The page is read more simply than a
browser reads it, so an odd page may be taken to name a file a browser
would not see named; the click still loads only what the list showed.
Every other rule still holds for them: no hidden file or folder in the
path or where it leads, though a page that is itself in a hidden folder
may load its neighbours there, only the kinds a page loads and scripts in
its own folder, the same size limits, and nothing from the network. A
script above the folder is never loaded, since a project's scripts are
where its keys are often kept, and a page at its project's top, or in no
project, loads anyhow only the scripts beside it, not those in the folders
under it. A file above the folder must lie inside the page's project, the
top of its git repository or the Chord project folder holding it,
whichever is nearer the page, and never the home folder, a folder above it
or the top of a disk, and on macOS and Linux one mounted inside another
too. A path written to climb out of it is refused before anything there is
looked for, and a symlink that leads out is refused. Each file is checked
again where it is each time it is read; on macOS and Linux a file with a
second name, a hard link, is refused, and a file is read only if it is
still the one checked. The page's scripts may then run the script files
allowed, at the addresses the app serves them at for that drawing, and no
other, and they can read whatever those scripts hold. What the click still
cannot load stays on the list with the reason.

The fourth tool, `selection`, runs the other way: the agent asks what the
user is looking at, and is told the file open in the viewer, whether as its
diff or as it is, the lines selected in it with the mouse or pointed at by
a tool, or what was presented, in words. "Explain this" then needs no path,
and lines selected in the viewer stay marked when the keyboard moves to the
agent, so they are still the answer while the question is typed. The app keeps that on record on
the project's machine, under the same directory as the request log, and
clears it when nothing is open.

Two more are for the agent to hand something over rather than show it.
`terminal` opens a new terminal in the panel with a command typed at the
prompt and not run, from the directory the agent works in: a dev server or
a watch the user asked for, which they start with Enter and keep. The
terminal belongs to the agent's session and goes with it; see
[the terminal panel](reference/layout.md#the-terminal-panel). The agent is told to
run its own commands itself.

![The agent types npm run dev into a new terminal; the user presses Enter and the server comes up under the panes.](tools-terminal.gif)

`needs_user` takes one line in `text`. An agent calls it when the requested
work depends on the user's answer, approval or action. Progress, completed
work and offers of more help need no such call. The session must belong
to Chord. In a terminal without turn reports, the agent is told to use
`notify`. Calling `needs_user` there does the same thing immediately and
tells the agent that no phone alert was sent.

The last `needs_user` call supplies the [question on the row](reference/sessions.md#what-a-row-says)
when the turn finishes successfully. Answering a permission or question
card clears earlier statements in that turn. A call made after the
answer still counts. An interruption or failure discards the statement.
In a terminal a new prompt also ends any unfinished turn. Chord records
who submitted each line, so its own reports, another session's messages
and the harness's task completions leave a standing question alone.
A failed turn can still send its usual finished alert. A question mark
in the answer has no effect. A [phone alert](reference/phone.md#phone-notifications)
follows the settings for questions.

`notify` leaves one line under the session's name in the sessions pane and
marks the row as wanting attention, unless the user is already looking at
that session. The line says what is done or why the agent stopped. The row
has room for a few words on one line and cuts the rest off, which the agent
is told. Looking at the session clears it. A line from an agent run by
hand in the project's directory, which has the same tools but no row of
its own, goes nowhere. What the agent is told follows where the user reads
it, which Chord puts in the agent's environment for the tool server
to read. A `notify` call never sends a phone alert or changes a question
left with `needs_user`.

In a terminal with turn reports the agent is told to call `needs_user` or `notify` once,
just before its final message. What an agent writes
there before a tool call is folded into one line on screen, whatever the
call is, and only the message after the last call of the turn shows in
full; so the agent is told that its answer belongs in that message, written
again there when a call had to follow it, and that a notify after the
answer would fold the answer away. It cannot tell whether the user is
watching, so it calls regardless, and never for progress. A turn that ends
without the call leaves a line all the same: the stop hook brings the
agent's last message, and the row takes its first line.

A session drawn as a conversation is not asked to call notify. Chord sees each of its turns end, puts the first line of the turn's
final message on the row and marks the row as wanting attention itself, so
the agent is told to open that message with the line that matters, to write
its answer whole there and to make no call after it. Only `needs_user`
belongs just before the answer. It is told that its thinking is never
shown, so whatever the user should read goes in a message's text, and that
a note is made alongside a call made while working, never between its
thinking and its answer. A notify it makes all the same puts its words on
the row in place of that line until its next turn. A turn that said nothing
leaves no line, and the row is only marked.

A starter the user writes to while its sessions run answers as its turn's
final message and ends its turn, and Chord wakes it when one of the
sessions stops or asks (see [orchestrator](orchestrator.md)). In a terminal
that holds only with these hooks on, since they are how Chord hears
the turn end; without them the starter is told to answer and then wait
again.

![The user asks one session to run the tests and moves to another. When the tests finish, the first agent's line appears under its row with the dot lit, and goes when the row is opened.](tools-notify.gif)

`note` keeps a note of the conversation, or its brief, and opens and closes
its open items, and `notes` reads them back: the open items, the brief and
the list, one note whole, or those found by their words. The agent is told
to keep a note whenever something settles and an item for whatever is
owed and not done in the turn, closed by its number once done or dropped,
in the same step as another call, to read
the open items before saying where things stand, and the matching notes
before asking the user about something it has no context for. [Notes](reference/sessions.md#notes)
says what they are for and where they are kept.

Ten more read and drive a tab of the embedded browser, within the session's
own tabs: opening, closing, listing and navigating one, reading it back as a
snapshot of text with a ref on everything a click or a type can reach,
clicking and typing by ref, reading its console, a screenshot, and running
script in its page. See
[browser](browser.md).

Four more read and change Chord's own settings, the appearance,
look, palette and its background, fonts, shortcuts and workflows, save a theme of the user's own and write
the user's own stylesheet, for when the user asks an agent for that: every
change is put to the user first. See [settings](reference/settings.md#an-agent-changing-them).

Seven more are the orchestrator's, for a session that starts and steers
other sessions: what they do and what the user is asked is in
[orchestrator](orchestrator.md).

## Removing them

Turning hooks off for a project removes the app's entries and nothing else,
in the project and in its worktrees. A Codex hooks file the app created and
emptied is deleted with them. Cleaning up a worktree takes its files with
it, and the tool server's entry for it in each account's Claude Code state
goes too. A worktree that went another way, removed by hand or deleted,
loses that entry the next time the hooks are turned on or off. Each
account's state file is read and written once for the project and all of
its worktrees. Each harness's adapter takes out what it installed, as
[harnesses](adapters.md#hooks-and-the-tool-server) describes. On a remote
project the same is done on that machine.
