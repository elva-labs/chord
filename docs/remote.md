# Projects on other machines

A project's path says where it is. `/home/ada/repo` is here;
`ssh://ada@box/home/ada/repo` is on `box`, as `ada`. The window never learns
the difference: every command the panes make routes by the path or pty id it
was given, and results and events come back with the host put back on. A
remote project has the same sessions, changes pane, file viewer, editor,
search and hooks as one here; the work happens on the machine the path names.

## The pieces

**The core** is everything that does not need a window, as
[architecture](architecture.md) describes. The desktop app wraps one core in
Tauri commands; the daemon wraps the same core in lines on stdio.

**The daemon** is what ssh runs, `chord-remote serve`. It speaks one JSON
object a line: requests in, answers and events out, with a pty's bytes as
base64 in an event of their own. Method names and parameters are the
desktop app's own command names and arguments, so the app forwards what its
window asked for as it is. Each request gets a thread, so a slow
`git status` never holds up a keystroke. The desktop's first line on every
connection is a `hello` asking for the daemon that stays, and `serve` is
then only a front: it reaches that daemon on a socket on the machine, as
[the daemon that stays](#the-daemon-that-stays) describes, and copies bytes
between its own stdin and stdout and the socket until either side closes.
A pairing's key can run only `serve`, so that is all it needs. A hello
that does not ask for the daemon, as some tests send, gets the core run in
`serve`'s own process, which ends when stdin does, with every session it
was running; on Windows, which has no daemon that stays, `serve` always
runs it so.

**The hub** stands between the daemon's core and its clients. Answers go
only to the client that asked, under the id it gave. Every event goes to
every client with a sequence number, and the latest events, up to 4 MB or
ten minutes, are kept so that a client can be sent what came after a number
it names. Each pty keeps its last megabyte of output with the running byte
offset; the client that started a pty hears it from the first byte, and
`pty_attach` sends any other client the bytes from an offset, then the live
ones. Nothing the hub sends waits on a client: each has a queue drained by a
thread of its own. A client with 4 MB waiting is sent no more of a pty's
bytes until it has drained, and then the rest from the ring, so a terminal
that prints faster than the link carries skips ahead rather than slowing
down. When a pty ends, a client still behind on it is sent, ahead of the
end, as much of the last of its output as leaves no more than 8 MB
waiting. One that falls 16 MB behind on events and answers is cut off, so
a client that stops reading never holds up an agent. Each connection to
the daemon is one client.

**The connection** is the near end: the process that carries the lines,
calls that block for their answer, events to a callback, and a pty's bytes
to the output attached for it. Bytes that arrive before anyone attached are
kept until they do. Whatever joins two stdios will carry it; ssh is what
does. When the process goes away the connection can be opened again over a
new one, and picks up where it was, as
[below](#when-the-connection-goes-away) describes.

**The router** reads a path or id: plain means the core here, `ssh://host/…`
or `ssh://host#pty-1` means the connection to `host`, opened the first time
it is named. What has no path to route by, a session's title, the end of
watching, is asked of every open connection.

## The daemon that stays

The daemon, `chord-remote daemon`, keeps a machine's sessions and terminals
running between connections. Each connection to it is one client of its
hub, and a connection going away is one client leaving: an agent goes on
with its turn while the laptop that started it sleeps, and the window picks
it up when it connects again.

### How it is found

The daemon keeps its socket, its locks, a record of itself (its pid, an id
for this run of it, its version and its protocol range) and its log in
`run` under the app's folder on the machine, `~/.chord/run`. That folder
has to be the user's own and not a symlink, and is closed to other users.
Where its path is too long for a socket, the socket is in a folder of the
user's own under `/tmp`, named for the user and the home, whatever
`TMPDIR` says, so every login finds the same one.

`serve` connects to the socket and sends the hello. When nothing answers
there, it starts the daemon, waits for it to say it listens, and connects
then. Two logins at once start one daemon: a front holds a lock while it
starts one, and the daemon holds another for its life. A daemon starting
waits a few seconds for one that is ending to let go of that lock, and a
front whose connection the daemon closes before answering, as one that is
ending does, tries again. A front waits at most thirty seconds for the
daemon it started, and fails then rather than hang. Each start, the way it
was started and how it went are noted in the daemon's log, which is the
first place to look when a machine will not connect.

The daemon is started in a session of its own, so the login that started
it ending does not take it along. It keeps that login's environment except
for the variables that belong to one ssh login: `SSH_CONNECTION`,
`SSH_CLIENT` and `SSH_TTY` are left out. Its `SSH_AUTH_SOCK` names a link
beside its socket, which each login with a forwarded agent points at its
own, so what the daemon starts reaches the agent of the latest such login.

Only a process of the same user may connect: the daemon asks the operating
system for the uid at the other end of every connection and closes any
other. Reaching `serve` already takes an ssh login as the user, through a
pairing's key or the user's own, so the socket adds no secret of its own.

### What a connection is sent first

The hello may name the run of the daemon and the number of the last event
the client heard. Where that is this run and the hub still holds what came
after, the client is sent that first and then what is live, and the answer
says it resumed. Otherwise the answer lists what runs, the integrated
sessions with their conversations and the ptys with the offsets their
rings hold, so the client catches up from the sessions themselves. The
answer always carries the run's id and a `seq`: the events sent after the
answer follow on from that number. It is where the client resumed from, 0
for the first client of a run, which is sent every event from the run's
start, and the latest event otherwise. The answer also lists the other
clients connected, by the name each gave. `chord-remote status` and `stop`
are not clients: they neither take that first replay nor count as
connected.

Beside the answer, accepted or refused, an `about` says what else is known
of the daemon: `installed` is `brew` where Homebrew put it there and
`script` for anything else, and the front adds `waiting`, its own version,
where the daemon it reached is older than the build on the disk, with
`running`, how many sessions and terminals that daemon runs.

### The idle limit

With nobody connected, an integrated session that is not at work stops
once twelve hours have passed for it, counted from the later of the moment
it was last at work and the moment the last client left. At work means a
turn runs or is coming, a command of the user's runs or waits, a subagent
works or the conversation is being compacted; a session waiting on the
user's answer is not at work. A terminal at its shell prompt closes after
the same twelve hours, and one running a command is never closed by it. An
agent run in a terminal rather than integrated is at work whenever it
writes output or is written to, and closes by the same rule once neither
has happened for the limit. A terminal is hung up on first, and killed
outright with its process group where it is still there a few seconds
later.

A client may ask for a longer limit in its hello, and the daemon keeps the
longest any client asked for. A client that connects afterwards hears an
`idle_stopped` event for each session and terminal the limit ended, or
finds them listed in the hello's answer, and the window says on each row
that it was stopped after the limit. With nothing running and nobody
connected for ten minutes, the daemon exits.

### Stopping it

`chord-remote stop`, run on the machine, stops the daemon and every session
and terminal it runs. On a machine signed in to the account, the service
then starts the daemon again with nothing running; `chord-remote sign-out`
is what stops it for good. `chord-remote status` says whether it runs, and
when it does, its version and protocol range, how many clients are
connected, how many sessions and terminals it runs, and its idle limit.
From the desktop, Stop sessions in the menu of any project on the machine
stops them all there, as [below](#when-the-connection-goes-away)
describes, and leaves the daemon to exit once it is empty.

Taking a pairing back by removing its line from `authorized_keys` stops
new connections through that key. It does not stop a daemon already
running or its sessions; `chord-remote stop` does.

### Logging out on Linux

Some Linux systems end every process of a user's login when the login
ends, whatever session it started: systemd-logind does when
`KillUserProcesses=yes` is set, which a few distributions do by default.
So where systemd runs for the user, the daemon is started in a scope of
the user's own through `systemd-run`, outside the login's. That scope
outlives the login only while the user has another login open or has
lingering on. Lingering is turned on once, on the machine, with

```
loginctl enable-linger
```

Without it, on such a system, the daemon and its sessions end when the
last login to the machine ends, and the desktop's next connection finds a
new run of the daemon and shows those sessions as ended while it was away.
Where the system leaves a login's processes alone, the default on most
distributions and on macOS, the daemon outlives the login as it is.

Windows has no daemon that stays: `serve` there always runs the core
itself, and its sessions end with the connection.

### Updating it

Putting a new build on the machine, by the install script, Homebrew or the
desktop over ssh, replaces the file and leaves a running daemon as it is.
The next `serve`, the new build, reads the running daemon's record. When
that daemon is older and runs nothing, no sign-in included, it is asked to
exit and the new build starts in its place, so a machine takes an update
by itself the next time it is idle. When it runs something, it is used as
it is, its sessions untouched, for as long as the two protocol ranges meet,
as [versions](#versions) describes. It goes on running the older build
until it runs nothing and a connection comes, or until `chord-remote stop`
ends it and its sessions. A daemon newer than the `serve` that reaches it
is always used as it is.

A hello with `restart: true` asks the front to stop an older daemon first,
with every session and terminal it runs, as `chord-remote stop` does, so
the build on the disk answers. A daemon of the same build or a newer one is
never stopped for it.

The desktop says so once per machine. While a busy older daemon is kept, a
toast at the window's top right says an update waits there, what runs on
the older build and that it updates by itself once nothing runs, with
Restart and Later. It shows the first time an app start finds that on the
machine; Later puts it away until the app starts again, and a reconnect
does not bring it back, though a change in what it says does. Settings has
a Remote machines tab listing every paired machine and every host a
project is on, with its Chord version, what runs there and what to do.
Restart asks first, counting what stops on the machine across its
projects, and what runs there that the window does not show, as another
computer's sessions in projects not open here. The connection is then
opened again with a hello that asks for the restart. Only that one
opening asks: a disconnect ends the ask, and so do two minutes without the
machine answering, after which it is opened as usual. Each conversation
that ran there is taken up again on the new daemon as Resume would, with a
line in its thread, those the window could not take up while the machine
refused it among them, and its shells close. One whose agent does not
start again shows why under that line.
The sessions keep working throughout while an update waits, so nothing in
the sessions pane changes for it. When the last session on a machine with
an update waiting ends while the window is connected, the desktop asks the
daemon to step aside with `daemon_retire`, and the next connection starts
the new build.

## Getting onto a machine

Two doors.

**A token from the machine.** Install the daemon there and run
`chord-remote connect`. It makes a key pair, authorises the public
half in the user's `authorized_keys` restricted to running the daemon and
nothing else, no shell, no forwarding, and prints a token holding the
private half, the machine's name and address, the user, and the machine's
own host key. Pasted into the desktop under Open remote project, in the menu on the sessions pane's title row, that is everything:
the key goes to a file only this user can read, the host key to the app's
own known hosts, and the connection opens. The token carries every address
the machine can find for itself, best first: the one a VPN such as
Tailscale gives it, the ones on its own networks, the one the internet sees
it as, and its name. The desktop tries them in turn and keeps the one that
answered at the front, so a machine at home is reached on its own network
from the sofa and over the VPN from elsewhere with the same token.
`connect --host <address>` puts an address of your own first; `--port`
likewise. The token is a credential: whoever
has it can run the daemon on that machine as that user. To take it back,
remove the `chord` line from `authorized_keys` there.

**A host the user's own ssh reaches.** Named as it would be on the command
line, `name` or `user@name`. The app runs the user's ssh client with the
user's login environment, so agent keys, hardware keys, jump hosts and the
ssh configuration all apply, the configuration's host names are offered as
suggestions, and the daemon is put on the machine over the same connection
when it is missing or older than the app, from the builds the app carries.
A newer daemon is left in place, so an app a release behind does not undo
an update another one made. This holds from the release that brought
protocol numbers on: an app from before it puts its own version in place
of any other, and calls for the daemon to be updated when the daemon is the
newer side.

Every destination is checked to be a name and never a flag, since ssh reads
an argument starting with `-` as an option and an option can name a command
to run.

## A machine is its host key

A paired machine is known by its host key. Its name is what every project
path carries, `ssh://ada@lab/home/ada/repo`, and never changes; its address
and port are kept beside it and are what ssh is told to reach, with the host
key checked under the name whatever the address. When the address changes,
running `connect` on the machine again and pasting the new token is the
whole of it: the desktop recognises the host key, keeps the name, and takes
the new address and key, so every open project on it keeps working. Two
different machines with the same name get a suffix on the second.

## Installing the daemon on a machine

```
curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh | sh
```

puts the build for the machine under `~/.chord/bin`. With Homebrew
on the machine, `brew install elva-labs/elva/chord-remote` does the
same into its own bin, and `brew upgrade` keeps it current; the token from
`connect` names whichever daemon printed it. Each release carries the
builds as assets, for Linux x86_64 and aarch64 and both macOS
architectures.

## Versions

The desktop and the daemon each speak a range of protocol numbers, kept
apart from the app's version. The first request on a connection is a
`hello` with the desktop's range; the daemon answers with the highest
number both speak and its own version. When the ranges do not meet, the
daemon refuses with both ranges and the side to update, and the desktop
shows that and does not connect. A daemon from before protocol numbers does
not know `hello`; the desktop then asks its version with `ping` and connects
only when it is exactly the app's own, saying to update the daemon when it
is not. How the numbers change from release to release is in
[releases](release.md#the-protocol-between-the-desktop-and-the-daemon).

A machine the user's own ssh reaches gets a newer daemon from the desktop
when its own is older, as [getting onto a machine](#getting-onto-a-machine)
describes. A paired machine is updated there, with the install line or
Homebrew, as [installing](#installing-the-daemon-on-a-machine) describes.
Either way a daemon still running sessions goes on running the older
build, as [updating it](#updating-it) describes.

When the ranges do not meet, the machine's rows stay dimmed and say what
is needed, since its sessions cannot be used from this app, and an opened
session says why where its composer was. The toast and the machine's row
in Settings say what to do:

- **Needs a restart.** The daemon is too old and a newer build is on the
  machine. Restart, which asks first, stops it and its sessions and starts
  the new build.
- **Needs an update.** The daemon is too old and so is the build on the
  machine, as on a paired machine updated by nobody. The desktop cannot put
  a build there, so it shows the command to run there, with Copy and Try
  again: Homebrew's upgrade where its daemon said Homebrew installed it,
  the install line where it said anything else, and from a daemon too old
  to say, both, labelled. Pairing with such a machine shows the same under
  Connect. A machine reached through the account shows `chord-remote
  update`, and Update there, which asks first since it stops what runs
  there, then asks the machine to update itself and says how it went.
- **Needs this app updated.** The machine runs a newer Chord than this app,
  so Chord here is the one to update.

The daemon was called `agent-workbench-remote` before Chord, and kept its files in `~/.agent-workbench`. On a machine with that folder, the daemon moves it over the way the desktop does its own, as [settings](reference/settings.md#an-install-from-before-chord) describes, and rewrites a pairing's line in `authorized_keys` to run it under its new name, the line's other options kept. The old build is removed once no line there runs it. It does so when the desktop puts it there over ssh, when the install script puts it there, when it is asked with `chord-remote migrate`, and whenever it is run with `connect` or `serve`. A machine that gets it through Homebrew, and that was paired before, is moved over by running `chord-remote migrate` once there. When the move cannot finish, `chord-remote migrate` says why and exits with an error, which the desktop shows when it is the one that put the daemon there.

## When nothing answers

Every address in the token is tried, and when none answers the desktop
says so with the addresses it tried. The machine is then on a network the
desktop is not, or the port is closed there. Three things work, and none
needs the app to change: a VPN such as Tailscale on both ends, since its
address is in the token; a port on the machine's router forwarded to it;
or a name in your ssh configuration that reaches the machine its own way,
through a jump host, a cloud provider's session manager or anything else
ssh can be told, named in the second field of the Remote dialog.

## When the connection goes away

The desktop asks for the daemon, so a connection that drops ends nothing
on the machine: its sessions and terminals run on there. The desktop tries
the connection again at once, then after 2, 4, 8, 16 and 30 seconds, and
every 30 seconds after that. It tries again at once when the computer
wakes, when its network changes, and when the user presses Try now. While
the computer has no network at all it waits for one rather than trying.

A connection that dropped while the computer slept often still looks open
when it wakes, since ssh notices a dead connection only after a minute or
more. So on waking the desktop asks every connected machine to answer
within 5 seconds, and takes one that does not for lost, which starts its
tries at once. A system says it woke before it has joined its network, so
the asking waits up to 30 seconds for a network, and then 3 seconds more;
with none by then it asks nothing, and leaves a dead connection to ssh. A
machine whose daemon does not keep its sessions is never asked, since
losing its connection would end them. macOS says when it wakes. Linux and Windows say nothing an
app can hear without more privileges, so there the desktop looks at the
clocks every 5 seconds and counts a look that comes 10 seconds or more late
as a wake. That hears a wake up to 5 seconds after it, also takes the clock
being set forward for one, and cannot tell a wake the system made for
upkeep from one with a user at it; an extra check of the connections is
all either costs. Connect in the remote picker on a machine that was let
go of tries it as Try now does, and keeps trying if that first try fails.

Each try opens a new process and sends a `hello` naming the daemon's run
it was connected to and the last event it heard. When the daemon is the
same run and still keeps every event after that one, it sends them, and
each terminal is sent its bytes from the first one the window did not
have: the window carries on as if nothing had happened, a reply that was
streaming included. Otherwise the daemon answers with what runs there.
Each conversation still running is read again from its snapshot and its
transcript, as after a reload, which loses the part of a reply that was
streaming and not yet written down; the one on screen says "Read again
from" the machine where its thread was redrawn. A session or a terminal
that is no longer there ended while the window was away, and its row says
so, or says it was stopped by the idle limit. Git status and the project's
details are read again either way.

A terminal's bytes may have moved on further than the daemon keeps. The
terminal is then reset, put back into the modes the program had set
before the kept bytes start, such as the alternate screen, mouse reporting
and bracketed paste, and given the bytes from the oldest kept, starting at
a point between two escape sequences. A line atop it says the earlier
output is no longer kept, until the user types in the terminal. A terminal
that falls behind its own output while connected, such as one printing a
large file, is reset the same way but says nothing. The modes put back are
those named; the scroll region, origin mode and a line-drawing character
set are not, so a program that set them draws plain letters for its lines
until it next redraws.

While a machine is out of reach its rows are dimmed and say Reconnecting,
the conversation stays readable but takes no message, its terminals take
no typing, and the changes pane is dimmed. After the first try fails, a
line under each of the machine's projects says it cannot be reached, when
the next try is, and offers Try now. The project's menu holds Disconnect,
which closes the connection, leaves everything running there and stops
trying until the user connects again, in later runs of the app too, and
Stop sessions, which asks first
and then ends every session and terminal on the machine. Quitting the app
asks first when a session there is working or waiting on the user, or a
shell there is busy, and offers to stop them there before quitting; idle
ones are left to the daemon's idle limit. The stop is offered only for a
machine in reach, and the question says when one is not. Where a machine
does not say it stopped them within 10 seconds, the question stays and says
so rather than quitting.

A window that opens or loads while a machine is out of reach asks the
desktop where it stands, so it shows the machine as Reconnecting or
Disconnected from the start.

## When the app opens again

Conversations on another machine are taken up again by their handle, as
after a reload. Terminal sessions and shells there are kept on record with
their pty, and when the app or the window opens they are shown again with
what the machine still keeps of their output, rather than resumed or
started anew, so a dev server left running in a shell is in reach again. A
terminal the machine no longer runs leaves its row to be resumed, and its
shell goes. One that ended there while the app was closed ends here too,
with its code.

A machine out of reach as the app or the window opens keeps all of this:
its conversations, terminal sessions and shells wait, saying they are
reconnecting, and are taken up once it is back. Until then no new run
starts for a conversation, so one still running there is never doubled.
A machine whose first connection of the app's run fails is Reconnecting
from then on, with the same tries and the same line as one that was lost,
and what waits on it is taken up when a try succeeds. A machine opening,
or being tried, holds up no other machine's calls.

## Several computers on one machine

Two desktops, say a laptop and a desktop at home, can be connected to one
machine at once, and both act on the same sessions. Each says who it is in
its hello: an id it keeps across its runs, and the computer's name. The
name is for saying who did what, not for trust, which is the ssh login's.

Every event goes to every computer, and a request from any is taken. A
session or shell started on one shows on the other, under each project it
has open on that machine, as an ordinary row that is unread until opened;
nothing opens a project by itself. What the other computer did is named
where it shows: a message sent from it reads "from" its name beside the
time, an answer to a question or a permission reads "on" its name, and a
session it stopped says "Stopped from" its name. What this computer did
itself is shown as it always is.

| Both computers… | What happens |
| --- | --- |
| send a message | Both go, in the order the machine took them; the second waits for the turn the first started. |
| answer the same question or permission | The first answer wins. The other's card closes into the answered line, with no error, even when its own answer was on its way. |
| take back a waiting message | Only the computer that sent it can, since its words go back into that composer. Send now works from either. |
| stop, interrupt or rewind | Done once; both follow it. |
| type into one terminal | The bytes interleave, as two people at one terminal. |
| use one terminal at different sizes | The terminal takes the size of the window that last typed or clicked in it, or pressed Fit here. The other draws it at that size, top left, and says it is sized for the window on the other computer, with Fit here. |
| watch files | The machine watches every file either one has open. |

**An agent's calls.** The calls an agent makes to the window, such as
starting or messaging another session, waiting on one, asking the user, or
the browser and settings tools, are carried out by one computer only, its
conductor: the computer that started the run, while it is connected, and
otherwise the one connected longest. The other shows the call: the row of
a session waiting on an ask there says "Waiting for you on" the
conductor's name, and the step reads as done from there once it is. When
the conductor leaves, its calls wait 45 seconds for it to come back, which
covers a reconnect, and are then handed to the next. A run's board lives
in the window of the computer that conducts it, so the other shows the
run's sessions but not its board. Only a desktop whose hello says it
conducts is chosen; a call made while none such is connected goes to
every computer there.

**Stopping and quitting.** A session is the machine's, so stopping it
stops it for both. The project's menu says which other computers are
connected, and the Stop sessions and quit questions say that they are
following the sessions too.

## Secrets

A secret given to a session on another machine goes to the daemon there
over the connection and is kept only in that daemon's memory, where its
commands run (see [secrets](reference/sessions.md#secrets)). It is never
sent there any other way. The daemon stopping drops it, and the window
reads which names each session holds again when the machine is back.

## Through the account

A machine with no window can also be reached through the Chord account's
relay rather than over ssh. Nothing about ssh changes for it; the two run
side by side.

`chord-remote sign-in` signs the machine in with a device code: it prints
a page to open in a browser on any computer and a code to enter there,
waits for the sign-in, and asks its user to confirm the login it signed in
as. When they do not, or the account has no keys yet, it signs out again,
installs nothing and exits with an error. A machine that is signed in
already is refused, to be signed out first. It then takes the account key by pairing, printing a code to type in
Chord on a computer signed in to the account, or, with `--key`, by having
the account key typed, registers itself as a device of the
account under the machine's host name, and keeps a machine id of its own
in `~/.chord/remote/machine`, which is never sent to the account. Its
account record lives in the system keychain, the macOS keychain or a
Secret Service on Linux, when it answers and can be written at sign-in.
Otherwise, as over ssh to a Mac where the login keychain is locked, on a
Mac nobody is logged in at, or where no Secret Service runs, it lives in
files under `~/.chord/remote/account` that only its user can read. The
machine reads its record from where the sign-in kept it. Files that hold
a record stay the place even once the keychain can be written, until the
machine signs out and in again; a record kept in the keychain is read
from it, and `chord-remote status` says the keychain is locked while it
is.
Last, it installs a service that keeps the daemon running. On macOS that
is a launchd agent in the user's background domain, which runs while any
session of the user stands, an ssh login or none, so a Mac nobody logs in
to at the desktop keeps hosting once someone has logged in after it
started. On Linux it is a systemd user unit, which asks first to turn
lingering on so the service outlives its user's login.

The service runs `chord-remote daemon --service`. That daemon never ends
for being empty, and when it does end, for a restart or `daemon_retire`,
the service starts the build on the disk in its place. On a machine where
the service is installed, a `serve` that finds no daemon starts it through
the service, and starts one itself only where that fails. A daemon started
that way, or one already running when the service starts, holds the
daemon's lock, and the service's daemon waits for it to end; meanwhile it
asks that daemon every 30 seconds to host over the relay, which it then
does, so the machine stays open to the account's devices. While the machine
is signed in it connects to the relay and lets any device of its account
open it, as the account's relay design sets out; each session opened
through the relay is one more client of the hub, like a connection over
ssh. A device may open it when the device list shows it with a certificate
under the account signing key the machine trusts and no removal the
machine verified names it. The machine reads the account's signed removals
itself, verifying each statement's chain and signatures, keeps what it
verified in `~/.chord/remote/removals.json`, and refuses a removed device
whatever the device list says, closing its sessions at once. When another
device says it holds a removal the server does not give this machine, or a
different one at the same place in the log, the machine accepts no session
until the log it reads holds what that device holds.

When the account rotates its signing key, the machine follows the chain of
rotation statements from the key it trusts to the new one, takes devices
certified under the new key, and keeps the removals it verified under the
keys before it. A new key reached any other way, as after the account was
reset, is not followed: the machine closes its sessions, disconnects, and
reads as signed out until it signs out and in again.

A device that asks for a version check, as every device answers for the
account's sync, is answered that the machine holds no version of any
record, since `chord-remote` syncs none, and its session is closed. A
check is not a client of the hub.

`hello`'s answer says `machine`, the machine id, and `account`, the account
it hosts for. Its `about.installed` says `relay` in place of `script`
while the daemon hosts over the relay, since `chord-remote update` updates
a build the install script put there.
On a machine in an account, `chord-remote status` adds to the daemon's own
status the account, this machine's device and whether it is registered, and
the relay's state for this machine with which devices have sessions open.
`chord-remote update` replaces the binary with the latest release of its
channel, or the one `--version` names, after checking its digest, and
restarts the service, asking first when sessions run. The beta channel
takes the newest release, pre-releases included, and the stable channel
the latest stable release. A binary follows the channel `--channel stable`
or `--channel beta` names, or else the one kept from its last update, or
else beta for a pre-release build and stable for a release; the channel is
kept after each update, so a beta build that updates to a stable release
stays on the beta channel. `chord-remote sign-out` stops the daemon and
its sessions, removes the service and signs the machine out.

A desktop asks for the same with Update there: it opens a session to the
machine and sends a `hello` with `update: true`. Whatever protocol either
end speaks, the host answers it itself rather than handing it to its hub:
it puts the latest build of its channel in place, answers `{ updated }`
with that version, `{ current }` with its own where it already ran the
latest, or why not, such as Homebrew keeping it, and once updated ends the
daemon for its service to start the new build. It runs one update at a
time: one asked for while another runs, or before the daemon has ended for
it, is refused. A desktop opened through the account updates as the app
does, and refuses such a `hello` at once, saying so.

### Opening one from the desktop

A desktop signed in to the account reads `GET /v1/relay` when the app
starts, again after a sign-in and each time the "Open a project on
another machine" dialog opens. When the relay is on for the account it
connects and asks which of the account's machines are there; when it is
off, blocked or wants a newer build, the dialog lists none and offers only
the ssh ways in. The list shows each machine by its name from the device
list, with its platform and where it stands: online, needing an update on
either side, asleep or offline with when it was last seen, or not letting
others open it. A machine is asleep once it said so on its way to sleep,
until it is there again. Only an online machine can be chosen; the others
are greyed.

Choosing one opens a sealed session to it through the relay and browses
its folders as over ssh. A project there has a path that starts with
`chord://<machine id>`, and the sessions pane shows the machine's name
beside it. The machine id is the machine's own and outlives its device id,
which changes each time it signs in again, so the desktop keeps the device
it last heard each machine id as in `~/.chord/remote/relay-machines.json`,
learned from the `machine` in each `hello` answer. Everything a project on
the machine asks goes through that session, which carries the same
protocol as an ssh connection, so sessions, terminals and files there work
as they do over ssh, and a session that goes away reconnects the same way.

While such a machine is out of reach for a reason the relay knows, its
rows say so in place of Reconnecting, and the line under its projects says
why from the first try: Asleep, with when it was last seen and that its
sessions wait there; Offline, with when it was last seen; Not open, with
where to turn opening on there; or Relay off, when the relay is off for
the account, wants a newer build or this app is signed out, with Settings
to see why. Its composer and terminals say the same. A machine the relay
lists as there is tried and shown as any other. The moment the relay hears
an asleep or offline machine again, its connection is tried at once rather
than after the wait between tries.

A machine heard on a new connection to the relay may be the same daemon
reconnected or a new one, as after its service restarted it, and a new
daemon drops the frames of a session it never held without a word. So
whenever a machine is heard on a new connection, the desktop sends a
`ping` on each session it holds with it and ends any session no frame
comes back on within five seconds. Its connection is then lost and
reconnects as any other: a daemon that kept its sessions takes it up where
it was, and a new one is another instance, so what ran on the machine
shows as ended and can be resumed.

Settings › Remote machines says at its head whether the relay is on for
the account and, when it is not, why. Under it are the account's machines
with where each stands, asleep apart from offline once a machine said it
was going to sleep, those that do not let themselves be opened greyed with
how to turn it on there, and a project here on a machine the account no
longer lists. Settings › Chord account says of each machine whether it can
be opened, and removing one closes its relay connections at once.

### Letting other machines open the desktop

A desktop can be opened through the relay too, once the person lets other
machines open it, with the switch under This machine at the foot of
Settings › Remote machines, which says first that the other machines can
then run commands here. That is off until turned on, and kept for the machine
alone in `~/.chord/remote/hosting.json`, outside the settings, so settings
sync never carries it to another machine. While it is on and the app runs,
the desktop's connection to the relay says it may be opened, and any
device of the account may open it on the same terms as a machine with no
window. The relay takes one connection per device, so the desktop hosts on
the connection it opens other machines with. Turning it off closes every
session other machines have open to it.

The desktop's core then has a hub in front of it, as a daemon's does. The
core's events go to the window and to the hub, and a terminal the window
starts sends its bytes to the window and to the hub's history, so a machine
that attaches later sees what came before. A terminal another machine
starts in a project open here shows in the window as one of its own, from
what the hub's history holds of it, then as it comes. Each session another machine
opens is one client of the hub, served as a daemon serves a connection,
except that it cannot ask the app itself to stop, retire or restart, as
`chord-remote` can ask a daemon. The desktop's own window carries out every conductor's call made
on it; another machine never does. Who typed in a terminal last sets its
size, and the first answer to a question put to the user is the one taken,
as between computers on one machine over ssh.

The desktop knows which machines are attached, since when and how many
sessions each has open. While any is, the status bar names it, or says how
many, and its popover and the Attached now list in Settings each can
disconnect one, which closes its sessions now; it may
open them again, and shutting a machine out for good is removing it from
the account. When the app quits, each attached machine is told before the
connection closes. When the system is going to sleep, each attached
machine is told so it can show the desktop asleep rather than offline,
until it is heard again; nothing is said when none is attached. macOS
says so before it sleeps, Windows through a suspend notification, and
Linux through logind, which the app holds back with a delay lock until
the machines are told. A second setting,
also off until turned on and kept in the same file, keeps the machine from
sleeping on its own while a machine is attached: a power assertion on
macOS, the thread's execution state on Windows, and an idle inhibitor lock
through `systemd-inhibit` on Linux where there is one. It is let go when
the last machine leaves, and never stops a sleep the person asks for.

## What is not there yet

- Harnesses are detected here, not there. The new-session choice offers the
  harnesses installed on this machine; one missing on the remote fails when
  it starts, in the terminal.
- Files dropped on a remote session's terminal type this machine's paths.
- Windows remotes are untried. The daemon builds there, but `connect` and
  the install step speak to a POSIX shell.

## Trying it without a second machine

`CHORD_REMOTE_COMMAND` names the process to run instead of ssh, `{host}`
replaced. The driver tier sets it to the daemon itself and opens the test
repository as `ssh://test/…`, so the whole road except ssh runs in CI. A
further test runs the real road, key, daemon install and all, against `sshd`
on the machine running the tests, when `CHORD_SSH_LOCALHOST=1` is set.
