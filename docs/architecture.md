# Architecture

## The rule

**Rust owns state, the webview owns pixels.** Every pty, git query,
filesystem watch, session index and hook lives in the Rust core. The Svelte
frontend renders and dispatches, and holds no truth of its own beyond what
it persists for the window: which projects are open, pane widths, names.

## The two halves

The frontend talks to Rust through one seam: a small interface of commands,
one output channel per pty, and a handful of events (a session ended, a
session got its id, the tree moved, a hook fired, a request came from one
of the agent's tools, where a connection to another machine stands).
Tests install a fake behind that seam and drive the real frontend without
Tauri, which is how the browser tier works.

The seam's shapes are kept apart from its calls, so the parts of the
frontend another device of the account can reuse import only the shapes and
the calls that device answers: the drawing of a conversation, a permission
or a question waiting on the user, and the painting of the theme. The window
gives them what they need from it beyond that: its sessions' names and the
way to each, what it kept of the messages sent from it, and where an answer
goes.

The Rust side is three crates. The **core** has no window attached: ptys, git,
the watcher, file reads and writes, the transcript indexes, the hooks, the
session log and the plugin processes, with an event sink and a per-pty output
that whoever holds the core provides. The **app** is the window: thin Tauri
commands over one core object, the native menu, the window chrome, and the
routing that sends a command to the core here or to the same core on another
machine.

The **link** is what any device of the user's Chord account needs to be one,
and nothing of the desktop: the account's cryptography, its keys held in the
platform's keychain, signing in, the account's devices and the keys they
are added and replaced with, the relay's frames and its connection to the
broker, the messages of the protocol a window speaks to a core over it, and
the relay's client, which finds the account's machines and opens sessions
to them. The connection that speaks the protocol over such a session is the
link's too: it matches answers to requests, and opened again after a drop it
goes on from the last event and the last byte of each terminal it had. The
core adds running a child process as the stream of one. The client takes the
device's hosting as something plugged into it: the desktop plugs in its own,
which lets the account's other machines open it over the same connection, and
a phone plugs in one that never hosts. Whatever is plugged in, the client
answers another device's check of which record versions it has read, from what
the device follows. It also opens the records the account syncs and reads
their bodies, while what most kinds of record hold and keeping a machine's
records in sync stay in the core. For a phone, which writes no records, the
link has a reader of the account's projects, sessions, look and themes. It
asks the account for what changed, keeps the records on the phone sealed as
they came, and opens them in memory only. Which project a record is of, and
the id a record must be under, are checked by the same code on a phone and in
the core, so both read the same projects and sessions. A phone can also change
its own name, and it takes up a new account key from the account as a computer
does. One that was removed, or left out of a new key, deletes its keys and the
records with them. The core builds on the link and gives it to
the rest of the code under the same names, so the core's hosting, sync and
terminals use it as they would their own. A phone signs in by proving its
device key, since it holds no refresh token: it asks the account for a ticket
it signs with both halves of that key and trades the ticket for an access
token, one renewal at a time however many callers ask. A phone app builds on
the link alone. It has no git, ptys, file watching or databases, on any
platform, which CI checks along with builds for Android and iOS. The account's
files, its lock and the log of token refreshes, go in a folder its caller
names: the app's folder in the user's home on the desktop, the app's own data
folder on a phone. Nothing in it initialises the platform when it loads; on
Android the app gives the keychain and the trust store its context before the
first call.

The **phone app** is a Tauri app of its own, in the same Cargo workspace as
the desktop so both build from one lock file. Its Rust builds on the link
alone, which the same CI check holds it to, and every command it answers
catches a panic at its edge and answers with an error that says nothing of
it. Keys and tokens stay in its Rust; no command hands one to the page. What
the phone's system provides, the keystore that wraps the device's keys, the
trust store, whether the phone is locked and has a screen lock, the prompt
for the phone's code, fingerprint or face, the shield that keeps the screen
out of the recent apps and, on Android, out of screenshots, and the network
it is on, is behind one interface that the tests fill with a stand-in.

The app opens its secure storage and the trust store as it starts, and stays
closed if either fails. It needs a screen lock on the phone and stays closed
without one. It starts locked, and opens once the person at the phone passes
the system's prompt; when the screen goes off it locks again and needs the
prompt once more. Android may tell an app in the background of the screen
only once it is back in front, so its page stays covered on the way back
until the lock has caught up. An iPhone does not tell an app that its screen
went off and suspends it soon after it leaves the screen, so there the app
locks whenever it leaves the screen, and asks the phone everything again when
it is back. Its page is covered from the moment the app stops being active,
before the app switcher takes its picture, until the lock has caught up.
Taking a screenshot cannot be blocked on an iPhone. An answer the phone does
not give, or gives late, keeps the app closed. Until it is open no command
answers with data and, on Android, its screen is shielded. Nothing it keeps
goes into a backup or a transfer to another device. A release build talks to
the production account service; a debug build installs beside it under an id
and a name of its own and talks to the development stage it was built for,
never to production.

Its page is a Svelte app of its own on plain Vite that takes the desktop's
style sheets, palettes, looks, fonts and components. A shared component
reaches its core by the same name on both, and the phone answers that name
with its own core, which states the desktop's types but holds only the calls
a phone has, so a shared component that calls anything else fails the
phone's type check. What only a phone does is a second, small interface
beside it. The page is drawn edge to edge under the system's bars and pads
itself by the insets the app's bridge reports, which also takes the bars'
appearance. Android's activity is the bridge there, since the WebView's
safe-area insets are always zero. An iPhone's is a script that reads the safe
area on the page and hears the keyboard's height from native code, which
keeps WebKit from moving the page for the keyboard itself. It also reads the
size of the system's body text and scales the page's text by it, which
Android's WebView does by itself. The bridge also says which phone it is on. The page's words that name a part of the system,
and what it offers of what only some phones do, come from one module that
reads it.

The git the core runs, for projects and for plugins, always works on the
repository in the folder it is run in. It clears the variables that name a
repository, a work tree, an index or an object directory before it starts, so
a core started from a hook or a rebase does not follow the caller's
repository. That includes the config git passes down from `git -c`, which can
name a work tree. The user's own config variables, such as `GIT_CONFIG_COUNT`
with its keys and values, and identity variables are left as they are.
The environment handed to agents, terminals and plugins is cleared of the same
variables, so a git typed into a terminal or run by an agent acts on the
project the session is in.

## The core elsewhere

The same core crate builds a daemon that speaks the core's commands as JSON
lines. The app reaches it on another machine of the user's Chord account
through the account's relay, end to end encrypted, and drives it exactly as
it drives its own core, with a path's `chord://<machine id>` prefix deciding
where a command goes. There the core lives in a daemon that keeps the
machine's sessions running between connections and serves several
desktops at once. [Remote](remote.md) has the whole of it. The same
binary is the tool server the agent talks to over MCP: a call lands in a
log under the app's directory in the user's home, which the core tails and
hands to the window as an event, and the one call that runs the other way,
what the user is looking at, reads a record the window keeps beside the
log. [Hooks](hooks.md) has the tools.

## Harnesses

A harness, Claude Code, Codex or Antigravity CLI, is a binary on the login shell's PATH,
started in a pty with the environment that shell would give it. The
differences between harnesses, how each is started and resumed, where its
past sessions are, what it calls a session, sit behind one seam. The core
describes each harness as data, and the lists and names that tell harnesses
apart, in the core and in the window, are built from that description. Each
harness's adapter also gives the reader of its own records, its past
sessions, their titles and earlier messages, how a conversation goes on and
goes back, the reader of its installed agents, the installer of the
hooks and the tool server in its own configuration, which also takes them
out again, copies a project's trust to its worktrees and says what its
hooks' events mean, the reader of an account's usage limits, and what a
start gives that harness alone. The core asks all of these without naming the harness,
and an account's directories are kept by harness id, so a harness added to
the core needs no field of its own in the settings, the core's protocol or
the window.
The description also says what the harness can do, as capability flags set
beside its adapter: who mints a session's id, where a terminal's turns are
heard from, whether going back restarts the run or puts files back, and the
like. The window decides how it treats a session by these flags and never by
the harness's id, and takes a harness it has no description of at the safe
side of each, as [what a harness can do](adapters.md#what-a-harness-can-do)
says.
[Harnesses](adapters.md) lists them, and a harness can also be [added by a manifest](manifests.md) without a build. A harness with a structured protocol
can instead run as a process the core speaks to in messages; see
[sessions in Chord](integrated.md).

## What is persisted

The core keeps what the harnesses themselves write, what the tools need,
what plugins are for, the session store and the user's settings: the
request log, the record of what is on screen, the plugin sources with their
clones and which of their plugins are on, the session list with kept names
and session tokens for the machine, and one settings file for the machine
with the user's own stylesheet beside it, all under the app's directory in
the user's home. The window remembers the workspace, the layout and the
looks in the webview's local storage, along with a copy of the settings to
paint its first frame with and fall back to when a core has none. What it
remembers that grows with the user's sessions, such as which were open,
their names, what each presented and what each started, is in a database of
the core's, keyed by the real project path. The webview refuses every write
past 5 MiB, so only a fixed list of small keys may stay in local storage
and any other key goes to the core.
[The window's records](release.md#the-windows-records) says how they get
there.
[Settings](reference/settings.md#where-they-are-kept) says how the file and that copy relate.
The runs of teams, the notes of sessions and the window's records are databases in the same
directory, and [the release doc](release.md#the-databases) says how their
tables change from one version to the next.
Hooks the user turns on are written into the project's own harness
configuration, and only there. A secret a session holds is kept in the
memory of the core running it and nowhere else (see
[secrets](reference/sessions.md#secrets)).
## What the window may load

The window carries a content security policy. It runs only the app's own
scripts, and reaches the network only through the core: its requests go to
the core alone, besides reading `blob:` addresses it made itself, and the
only image it loads from the web is the picture of the user's Chord
account. Styles may be written into the page, which the themes and the
user's stylesheet need, and images, fonts and media may come from the app,
from `data:` and `blob:` addresses, and from the files a presented page
loads. The only object it embeds is a PDF the viewer shows, from a `blob:`
address of its bytes, which markup in a document cannot make. The app's
own scheme is named only in the form the platform's webview takes it.

What the window draws in frames of its own, a presented HTML page, a
plugin's page and the frame Mermaid lays diagrams out in, is served by the
app from addresses of its own, under a random token for each document, so
a frame takes no policy from the window and runs only under its own. Each
is held to no network and to a sandbox with no origin, and a frame may load
only what the app serves for frames, so none can navigate itself to the
web. A frame cannot call the core either: on macOS, where WebKit lets a
frame post to the window's message handler, a message from anything but
the window's own page is dropped before the app reads it. The app keeps a
bounded number of frame documents and lets the oldest go; a frame that
loads again after its document went is handed it anew, and a page the app
cannot serve says it could not be drawn. An image from the web that a
Markdown document names, once the user loads it, is fetched by the core
on the user's machine and drawn from its bytes, also for a document on a
remote machine; the remote daemon never fetches from the web for the
window.

Before a presented page or MCP app runs, the desktop window registers
it with Rust. While any are live the window sends a heartbeat twice a
second and keeps a copy of the session list, drafts and terminal handles
in the desktop process. Sleep, a gap in native sampling or loss of
foreground focus resets the wait. The native question can open even
when JavaScript cannot run. A heartbeat or navigation invalidates a
pending stop.

On macOS a reload can queue behind a busy script. The desktop checks
for a private WebKit method that resets the view's web content process.
Without it the desktop requests a normal reload. On Linux it asks
WebKitGTK to terminate the view's web process and reloads the view.
On Windows it asks WebView2 to reload the control. The new document
takes the saved state once and gets a new identity for its heartbeats.
See [window recovery](reference/sessions.md#when-a-page-stops-answering).

A presented page loads the files in its own folder from an address for
that drawing alone. When the user asks to load it anyhow, the app gives a
new drawing an address that holds the folders from the page's project down
to its own, so a file the page names above its folder is asked for under
the same token and one above the project never is. The drawing keeps the
files the list showed that the core allowed when the user asked, the core
checks each again as it is read, and that drawing's frames may run the
script files among them by their whole addresses, and no other. The window
lets each drawing go once it draws the page again or stops showing it, and
the app keeps a bounded number, so a drawing's address answers nothing
after. What it covers is in [the agent's
tools](hooks.md#the-agents-tools).
