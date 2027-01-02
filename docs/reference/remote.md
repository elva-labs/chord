# Projects on other machines

Follow the [remote project guide](../remote.md) to connect two computers.
Use this reference to [install a server](#installing-the-daemon),
[control desktop access](#letting-other-machines-open-the-desktop)
or [troubleshoot a connection](#when-the-connection-goes-away).

Chord’s relay carries encrypted messages between devices on the same
account. A local path looks like `/home/ada/repo`. A remote path looks
like `chord://<machine id>/home/ada/repo`. The sessions pane shows the
machine’s name beside the project. Sessions, Git operations, file edits,
searches and hooks run on that machine.

## Setting up a server

### Installing the daemon

For a matching prerelease, copy the command from **Settings** ›
**Your machines** › **A server**. To install the stable daemon manually, run

```
curl -fsSL https://raw.githubusercontent.com/elva-labs/chord/main/scripts/install-remote.sh | sh
```

The script puts the binary under `~/.chord/bin`, and
leaves the PATH as it is, so the program is run by its whole path. With
Homebrew on the machine, `brew install elva-labs/elva/chord-remote` does the same into its own
bin, and `brew upgrade` keeps it current. Each release carries the builds as
assets, for Linux x86_64 and aarch64 and both macOS architectures.

`CHORD_VERSION` names the release. Without it the script takes the latest
stable release, which has a build of `chord-remote` from 1.0.0 on. An app that
is a pre-release names its own version in the install and update commands it
shows, and a stable one leaves it out.

### Signing it in

```
~/.chord/bin/chord-remote sign-in
```

A Homebrew install is run by its name alone, as the commands below are written.
Your machines in Settings gives installing and signing in as one command to
copy, under A server.

`chord-remote sign-in` signs the machine in with a device code: it prints a
page to open in a browser on any computer and a code to enter there, waits for
the sign-in, and asks its user to confirm the login it signed in as. When they
do not, or the account has no keys yet, it signs out again, installs nothing
and exits with an error. A machine that is signed in already is refused, to be
signed out first.

It then takes the account key by pairing, printing a code to type in Chord on
a computer signed in to the account, or, with `--key`, by having the account
key typed, registers itself as a device of the account under the name it
last had in that account, or the machine's host name the first time, and
keeps a machine id of its own in `~/.chord/remote/machine`, which is never
sent to the account.

Run `chord-remote status` to check the sign-in. When the server cannot
verify a new account key, `chord-remote sign-in` resumes setup for the
same account. Approve the code on another computer or use `--key` with
the newest account key. A locked keychain
can prevent the daemon from using an existing sign-in. A server without
a writable keychain at sign-in uses private files under the user’s home.
Protect that account when granting shell access.

Last, it installs a service that keeps the daemon running. On macOS that is a
launchd agent in the user's background domain, which runs while any session of
the user stands, a remote login included, so a Mac nobody logs in to at the
desktop keeps hosting once someone has logged in after it started. On Linux it
is a systemd user unit, which asks first to turn lingering on so the service
outlives its user's login.

Once signed in, the machine is listed on every desktop signed in to the
account. `chord-remote status` says the account, this machine's device and
whether it is registered, the relay's state for this machine with which
devices have sessions open, and the state of [the
daemon](#the-daemon-that-stays). `chord-remote sign-out` stops the daemon and
its sessions, removes the service and signs the machine out.

## Opening a project there

Pick a computer in the [sessions pane](sessions.md#sessions-on-other-machines)
and use + or the pane's menu to open a project, start one or clone a repository.
The machine list shows each computer's name from the device list,
its platform and where it stands: online, needing an update on either side,
looking for it, asleep or offline with when it was last seen, or not letting others open it. An unheard machine is never listed as refusing. Discovery asks again after 1, 3, 7 and 15 seconds and ends after 31 seconds; unanswered machines then show offline. A host that reads a newly verified device certificate announces itself to that device. A
machine is asleep once it said so on its way to sleep, until it is there
again. Only an online machine can be chosen; the others are greyed. Choosing
one opens the [project dialog](sessions.md#opening-and-creating-projects)
with Open a folder, New project and Clone a repository. A machine without
`createProject` or `cloneRepository` in its greeting still opens folders.
The unavailable choice says which Chord it runs and how to update it. Updating a server stops
what runs there. A desktop updates through its own app. Back to machines returns
to the list to pick the machine again. For creation over the relay the
host checks the device against its own verified list when the session
opens. Only a listed Mac, Windows or Linux computer may create projects.

Where there is no machine to list, the dialog says why, with a way to the
Chord account when this app is signed out.

Phones run no sessions and stay out of the picker. They appear in
Settings › Your machines, where a phone
is [added](settings.md#adding-a-phone). The
[Android preview](phone.md) has installation and privacy details.
[Phone image reads](phone.md#images-in-earlier-messages) use
session tokens and picture ids. The host gives conversation traffic
priority over queued picture parts.

[Settings › Your machines](settings.md#your-machines) shows the
relay status, the account's devices, live session counts and what each
[version](#versions) needs. It also lists projects on machines no longer in
the account. Removing a machine closes its relay connections at once.

The desktop reads whether the relay is on when the app starts, again after a
sign-in and each time the dialog opens, and then asks the relay which machines
are there. The machine id in a path is the machine's own and outlives its
device id, which changes each time it signs in again, so the desktop keeps the
device it last heard each machine id as in
`~/.chord/remote/relay-machines.json`, learned from the `machine` in each
`hello` answer.

### A machine's name

A machine is named everywhere in the window by its name in the Chord account,
from the device list: in the dialog that opens a project there, in Settings,
on a project there, in a session's hover and on the status bar while one of
its sessions is on screen. The name starts as the computer's own when the
machine first signs in. A machine whose name is the same as this one's reads
`the other` before its name, so the two are never taken for each other, and
its row in Settings says it has this machine's name and that renaming it
tells them apart.

Any machine of the account can be renamed from Settings › Your machines:
another machine from its row in the list, which has Rename, and this machine
from the first group on the page. Rename turns the name into a
field with the whole name chosen, so typing replaces it. Return keeps the
name typed, as does a click away unless the field is empty or unchanged, and
Escape leaves the name as it was. A name that is empty, longer than 63 bytes
or holds a line break or tab is refused before anything is sent. The reason
shows under the field, as does the reason the account did not take a name,
such as a machine no longer in the account. Opening Rename on another row
while a name is on its way leaves that name to finish on its own: where the
account does not take it, the reason shows under that machine's name until
its Rename is opened again or a later name for it is taken. A field whose
row leaves the list closes and sends nothing, and stays closed when the row comes back. A field
whose row moves, as rows do when a machine comes online or goes to sleep,
stays open with what is typed in it.
The account keeps the name sealed with its keys, so only machines of the
account read it.

The new name is everywhere in this window at once. The account's other
machines show it once they next read the account's changes, which each does
as it starts, when its window takes the focus, when it writes a change of
its own and at least every five minutes: a rename is one of those changes,
and on reading it a machine lists the machines again and shows the new name
in the footer, the hover, the tags and the dialog without Settings being
opened. A machine renamed by another takes that name as its own. A machine
away for longer than the account keeps its changes lists the machines again
when it is back, so it shows the names changed meanwhile.

Each computer keeps on its disk, in its Chord folder and readable by its
user alone, the name it last had in an account and which account that was,
apart from what signing out deletes. A sign-in on that computer to the same
account registers it under that name again; a sign-in to another account
registers it under the host name until it is renamed there. The app keeps
the name each time it lists the machines. `chord-remote` keeps it as it
signs in, each time it reads the account's devices while it runs, which it
does as it connects to the relay and at least every five minutes, and as
`chord-remote sign-out` runs, so a name another machine gave it is kept as
of its last read though its sign-in lapses or another machine removes it. A
machine with no window is renamed from any desktop of the account.

### A project with an ssh:// path

Chord does not reach machines over ssh. A project whose path starts with
`ssh://`, opened by a version that did, stays in the sessions pane with a line
that says so and Remove, and nothing is asked of its machine. Sign the machine
in with `chord-remote sign-in` and open the project again from the list above.

The app deletes the ssh keys and known hosts such a version kept in
`~/.chord`, and keeps its list of machines as `remotes-from-ssh.json`. On the
machine, `chord-remote` removes the lines in `~/.ssh/authorized_keys` whose
key could only run it, when its daemon starts, on `sign-in`, `update` and
`status`, and on `chord-remote migrate`. Every other line is left as it is.

## Letting other machines open the desktop

**Use this machine from my others** in Settings › Your machines lets
your other machines and phones see sessions, start work and run commands
here. A phone may [run a command offered by the agent](phone.md#commands-offered-by-the-agent),
take back a waiting command and stop a running one. When this desktop joins an account with another device, or a second
device joins, Chord asks once. A desktop already signed in with other
devices gets the same question. It appears above the composer or at the foot
of the pane after three quiet seconds. It waits for menus, dialogs and other
questions to close. Turn on allows access and Not now leaves it off. Closing
the window without answering leaves the question for next time. A desktop already open to others skips the question. Adding a phone
has its own [question](settings.md#adding-a-phone).

Access starts off for each account. Chord keeps the answer, access and the
keep-awake choice for each account on this computer in
`~/.chord/remote/hosting.json`. These choices do not sync. Signing out closes
access. Signing back in to the same account restores its choices. Chord
assigns an existing switch without an account to the account signed in when
it first reads the switch. With no account signed in it stays closed. While it is on and the app runs, the
desktop's connection to the relay says it may be opened, and any device of the
account, a phone included, may open it on the same terms as a machine with no
window. The relay takes one connection per device, so the desktop hosts on the
connection it opens other machines with. Every device paces what it sends on
its connection to 80 publishes and 409,600 bytes in any second, below what
the relay allows one connection. A few frames, such as the `here` a device
says on connecting, go without waiting but still count. A desktop that hosts
counts what it sends as a host and as a client against that one limit, and
while both have something waiting they go a frame each in turn, so a large
transfer on one side never stops the other. Turning hosting off closes every
session other machines have open to it; the closes go without waiting, and
what the host had waiting is dropped.

For a [direct connection](../direct-connections.md), a Mac open to other
devices can listen for up to 15 seconds after a paired Android phone
asks through its encrypted session. The listener uses one
temporary TCP port on the private address and interface that reach the
phone. The Mac sends the address, port and a fresh key and secret inside
the session. Nothing is broadcast. One authenticated connection carries
the encrypted frames, with the relay still connected. A session that has
used the link has [longer waits for recovery](../direct-connections.md#limits-on-sending-without-an-answer)
during a relay renewal. The daemon, Linux and Windows open no such port.

The desktop's core then has a hub in front of it, as a daemon's does. The
core's events go to the window and to the hub, and a terminal the window
starts sends its bytes to the window and to the hub's history, so a machine
that attaches later sees what came before. A terminal another machine starts
in a project open here shows in the window as one of its own, from what the
hub's history holds of it, then as it comes. Each session another machine
opens is one client of the hub, served as a daemon serves a connection, except
that it cannot ask the app itself to stop, retire or restart, as
`chord-remote` can ask a daemon. The desktop's own window carries out every
conductor's call made on it; another machine never does. Who typed in a
terminal last sets its size, and the first answer to a question put to the
user is the one taken, as between [several computers on one
machine](#several-computers-on-one-machine).

The desktop knows which machines are attached, since when and how many
sessions each has open. While any is, the status bar names it, or says how
many, counting phones apart, and its popover and the Attached now list in
Settings each can disconnect one, which closes its sessions now; it may open
them again, and shutting a machine out for good is removing it from the
account. When the app quits, each attached machine is told before the
connection closes. When the system is going to sleep, each attached machine is
told so it can show the desktop asleep rather than offline, until it is heard
again. A desktop watching the list also hears when the machine sleeps.
macOS says so before it sleeps,
Windows through a suspend notification, and Linux through logind, which the
app holds back with a delay lock until the machines are told. A second
setting, also off until turned on and kept in the same file, keeps the machine
from sleeping on its own while a machine is attached: a power assertion on
macOS, the thread's execution state on Windows, and an idle inhibitor lock
through `systemd-inhibit` on Linux where there is one. It is let go when the
last machine leaves, and never stops a sleep the person asks for.

Selecting a session on another machine [opens its live
conversation](sessions.md#opening-a-session-on-its-machine).
Like the phone, the desktop looks up the session by token in
`sessions_held`. It can use the computer’s live list and read the
[latest messages first](sessions.md#opening-a-session-on-its-machine).
It follows the run by its id even when the machine's
own window started it. Only an integrated session without a run needs
`sessions_held_resume`.

### Sessions on screen

When both ends of a relay connection say `onScreen` in the hello, the
client sends the host its complete set of visible run and terminal ids
in a `ping`. Each connection has its own set. A desktop includes split
terminals and the sessions visible in its other windows. A visible
window counts even without keyboard focus. Hidden or minimised windows
contribute nothing. A locked or backgrounded phone sends an empty set.
Marking a turn or question seen still depends on attention.

The host sends the first piece of a block straight away. Off screen it
combines adjacent pieces of text, thinking, tool input or output and
command output. A complete text block replaces its pending pieces.
Otherwise the host sends them when the run comes on screen, before
other events for that run, when the buffer fills or after about a minute.
During a snapshot the pieces travel separately so the reader can tell
which output the snapshot already includes. Lists, state
changes, requests, notifications, usage, presentations and transfers
continue as usual. Terminal bytes wait in the scrollback ring at the
reader's offset. The host drains them before a resize or exit and in
time for the window to track a terminal agent's activity. Shell output
with escape sequences goes through immediately, so hiding a shell with
coloured output saves little.

The client repeats the set on reconnect, renewal and a gap. On resume
it includes the last event number for each unfinished stream. The host
can then replay missing pieces even where another run advanced the
connection's event number. The log must still cover the gap since that
number. An older position for one run blocks replay only when a piece
the reader missed has left the log. The host tracks the last piece
evicted from each run until the run's end also leaves the log.
An unknown view or a peer without the capability gets the full stream.
List watches, local sessions and SSH connections use their usual delivery.

### Watching another computer

While its window is open, a signed-in desktop follows the session list of
each other computer in the account. The relay checks the device list,
certificates and removals as it does when opening a project. Phones and
this computer are left out. A computer can be connecting, online, asleep,
offline with a last sighting, closed to others, or waiting for an update
on either computer.

Each snapshot and change says whether the account's list of computers
is known. A confirmed sign-out counts as a known empty list. A cached
list alone cannot confirm that a computer has left the account.

An open host advertises list watching in its signed discovery message and
confirms `watchHeld` in the greeting. A computer without support needs
an update. The desktop never opens a regular client to get its list.
Watching and opening a project share the relay connection. They have
separate encrypted sessions and replay positions. A new greeting replaces
only the same kind of session from that device.

A watcher can ask for the list and ping the host. It hears only list
changes, sleep and the end of the session. It does not appear among the
attached devices, keep the host awake or count as someone reading a
conversation. After an interruption it waits for a ping reply behind a
complete replay or asks for the whole list again. It applies changes heard
during that read to the answer in order. A wait it does not recognise
still marks the session as needing the user.

Only the signed discovery message says whether the host lets others open
it. A host checking a removal can temporarily refuse a session. The
desktop keeps the last list as out of date and retries with backoff.

The desktop keeps the last lists in a private file under the user's home
folder, for that account alone. The file holds at most 8 MiB in total.
An oversized save discards the previous file. A restart can show these
rows while the host is away. An empty list replaces the old one.
Closing access clears the rows and projects. A successful account listing
drops computers that left the account. The desktop groups writes over
three seconds and saves pending changes on exit. Dropping a list updates
the file immediately. Signing out, removal of this computer or a refused
refresh token clears the file and ends all watches. A network failure
during refresh leaves the lists in place.

### The sessions a machine holds

Another device of the account that follows a machine's sessions asks it for
`sessions_held`, which answers with the list, and hears a `sessions_held`
event each time they change, with the sessions that changed and the tokens
of those that went. Each session comes with its token, project, title,
harness, conversation, harness account, when it started and last had a
turn, whether a turn runs where that is known, where it works, the id of its
run while one is up, its model, the mode it runs in where that is known,
whether it is unread, whether the user moved it into Earlier, whether
its project stands under Inactive where a window knows, whether it runs in a
terminal, and whether it waits on
a question, a permission or nothing. A request of an unfamiliar kind
counts like a question and its row says “Needs you” on desktop and phone.
A request can also come with a line of
at most 160 characters saying for what: the question, or what its agent wants
to do with the command or file it names, worded as the ask card words it. As
that line may hold a command or a path, it goes only over the encrypted
connection and is in no record the account's service keeps. A failed start uses the
same line for its reason, including a terminal that could not start.
The optional `startError` and `needsTrust` fields let another desktop
distinguish a failed start from a sleeping session. Only an outstanding
decision sets a permission wait. The phone shows the reason for a
failed start and directs desktop questions to the session's computer.
A running terminal has no such line. A question left at the end of a
conversation turn names the turn and has no request id. Opening it reports the turn as seen.

Open start and review cards travel with the session list and its updates.
Desktop cards for settings and trust travel separately from the choices a
phone understands. A trust card shown before a run starts belongs to one
showing on the waiting row and checkout. Each answer names the question and its mark.
The host checks the offered choice and closes the question before telling
its window to act. A secret prompt carries only its name, reason and id.
The value goes directly over the sealed connection to the computer
holding the request. It never enters the session list or answer mailbox.

The computer recognises a phone by its verified Android or iOS platform
on the relay or by `phoneList` in its greeting. This includes older phone
apps that omit the flag. The greeting skips the separate inventory of
runs and terminals. The computer leaves
chats out of the phone's list, updates and replay. A change to chats alone
gives the phone an empty update with the same sequence number. Desktop
watchers receive the same changes without chats. Regular
desktop clients receive the full update. A watcher also receives the
projects, including open projects with no sessions. Each folder comes
with its name, its Git identity where available and whether it is inactive.
A row names its folder and includes the last line shown under its title
when known. The list includes
the fields for display, grouping and actions. For rows with `historyByToken`,
the computer looks up the current conversation, folder and harness account
when the phone reads history or images by `heldToken`. Older computers send
the complete rows. The [phone](phone.md#connection-recovery)
uses a complete event replay to resume a list it still holds.

A finished child keeps its token and conversation details even when
its starter is gone. Reading it sends the changed row, so other windows
can clear their unread marks. Only a token the machine no longer holds
is reported as gone. The [phone](phone.md#sessions-started-by-sessions)
uses the starter token to decide which rows to show. An empty starter
identifies a start by an outside agent without sending its folder.
An absent starter leaves the row visible as a main session.

A desktop answers from what its window holds. The window tells its core of
every session row it holds whenever one changes. The core keeps the
sessions of the projects on this machine, leaving those of projects on other
machines to them. With the window closed it holds none. A machine with no
window, such as one running `chord-remote`, answers from the agents it runs,
with the token, project and title its session store keeps for each where its
start did not say them, and from each conversation its store keeps that no
longer runs, with no run, as a window lists a session that ended, under the
account whose directory holds it. A terminal that did not say its
conversation takes the newest its store keeps under its token. No session
there is unread, one that runs names no last turn, and whether a terminal's
turn runs, its mode and what it waits on are not known. While a device is
connected it looks every two seconds whether what it holds changed, as long
as something runs, ran at the last look, or its session store or settings
were written since.

An integrated session that ended can start again from its conversation with
`sessions_held_resume` and its token, as its row says it: the same harness,
account, folder, model, mode, effort and Codex profile, reading only if it
did. A session that ended on a machine with no window keeps no effort or
profile, so it starts at its harness's own, and it reads only unless the
machine kept that it ran writing. It starts only a session the machine holds
that has a conversation and no run, never a new one, and never one that runs
or is being started there whatever its row last said, or one that went on on
another machine.

Every client of the machine is told of the start as that device's, by the
session's token, and a device whose hello named no client is told as another
device. A window that holds the session follows the new run in the row it
already has: its conversation, its state, what it waits on, and where its
messages go. While a device starts a session again, the machine refuses a
window's start of the same session. A window whose own start came up as the
device's did stops its own run and follows the device's, and a row that
follows a run another device or computer started again stops the run it
leaves, so a session never runs twice.

Read marks are shared, between desktops as well as with any other device. A
device that read a session marks it read with `sessions_held_read`, its
token, and when the last turn it saw was, as the session's rows said it: the
time is the machine's own, so no two clocks are compared. Every window that
holds the session marks it read, as if it had been looked at, unless the
session had a turn after that one, which stays unread. A session read in a
window is told as read with the window's next report. A window that reads a
session of a project on another machine sends that machine the mark the same
way, naming the last turn as that machine's `sessions_held` events last said
it, or none where none said it since the window began listening or since
that machine came back unable to send all it said while away, as no turn it
was not told of is taken for the last. A mark another machine sends of its
own session is weighed against that session's last turn as that machine told
it, so every time compared is that machine's. A window that hears from
another machine that a session it held unread was read there marks it read
too. A machine with no window shares explicit read and unread marks.

A machine that answers `sessions_held` as a method it does not know runs a
build from before it, and has none of this.

A device can mark a held session unread with `sessions_held_unread`, naming its token. The machine tells its windows and followers the mark. With no window it keeps the mark in memory until a device reads the session or the machine ends. A machine that does not know the method needs an update before it can share unread marks.

A move requires `sessionTransfer` in the desktop hello and in each
`session_hold` or `session_take_in` request. Without it the peer needs
a newer Chord. A desktop with `sessionHold` accepts `session_hold`
for a [move between machines](sessions.md#holding-a-session-for-a-move).
Each request names the session token, the destination device and the
claim. Repeating it checks progress and renews the hold: `waiting` for the
turn to end, `uploading` once the session is stopped, and `held` when the
account has the offer. The destination can ask to interrupt the current
turn or cancel the claim. A destination that takes in [the messages of
phones that wait](../integrated.md#when-the-session-moves) sets
`takesMessages`. A machine that signs in again keeps its sessions
under its new device id, and settles a hold made under the earlier one.

A desktop advertising `sessionTakeIn` takes in a session [sent from
another machine](sessions.md#moving-a-session-to-another-machine).
The sending desktop holds the session itself, for the device id the other
one gives. `session_take_in` names the session token. Without a claim it
answers that device id and any checks it can make. The checks for an
offer include the canonical git remote in `remote`. The destination
matches the open projects by git identity. An optional `folder` limits
the search to that checkout, including one just cloned. With the claim
of the hold it starts the move, once for a claim, and
each further call says how far it is or how it ended, which is kept for ten
minutes. It also takes another agent account to use, the warnings the user
went on past, and a cancel. With `arrival` and the claim it answers only
how that machine keeps the move, with whether it can be undone, or none
once the session went on there or left. `session_move_back` names the token
and the claim, and gives a session back that nothing was done in since. A
session that moved there under another claim since is left alone. A machine without the capability needs a newer
Chord before a session can be sent to it.

### Notification reports

After writing its sealed notification choices, a phone sends
`notification_choices_changed` with empty parameters to connected hosts
that list `notificationRefresh` in their hello. Each host reads the
records from the service. It accepts one such refresh every three seconds
and combines intervening requests into one more read.

A host that lists `notifications` in the `can` of its hello accepts two
reports. Both name a session by its token and go to the machine that runs
it. The desktop reports an open remote view even with phone notifications
off, so its host keeps the session open. For seen reports the desktop
checks that a phone has notifications on. Desktop seen reports and phone
reports require notification support from the account service and a
conversation in front while unlocked and within three minutes of input.
The host checks that it
holds the session and keeps each connection's open report separately.
A phone can report only the conversation it follows on that machine.

* `sessions_held_open` carries `token` and `open`. Each client reports true
  when it starts showing the conversation and every ten seconds while it
  does, then false when it stops. The host clears a connection's reports
  when it disconnects. An open report expires after 30 seconds.
  With `snapshot: true`, an open can return the unseen ended `turn` and
  `requests` as pairs of session token and request id. Clients match the
  card on screen to the session that asked. A phone can also match
  a question visible under [presented files](phone.md#presented-files).
  The desktop can also match a terminal whose request id only the host
  knows. An older host can answer null.
* `sessions_held_seen` carries `token`, optionally `turn` and a list of
  `requests`. The turn is the host's `eventTurn` in milliseconds. It covers
  that turn and earlier ones. The host accepts a request id from the
  asking session or its starter. When the same id belongs to more than
  one request in the reported conversation, the host marks none of them
  seen.

A held row can include `requests`, the ids waiting there, `seenRequests`,
those of them the person has seen, and `seenEventTurn`, the latest event turn
seen. The window uses `lastTurn` for activity time and `seenTurn` for the
read mark on that clock. A report covering the current event turn marks
the row read through its activity time. Reading a list, marking a row
unread and the older
`sessions_held_read` leave notification state alone.
[Host notifications](phone.md#host-notifications) describes
how the host uses the reports.

## The pieces

**The core** is everything that does not need a window, as
[architecture](../architecture.md) describes. The desktop app wraps one core in
Tauri commands; the daemon wraps the same core in lines of JSON.

**The daemon**, `chord-remote daemon`, speaks one JSON object a line: requests
in, answers and events out, with a pty's bytes as base64 in an event of their
own. Method names and parameters are the desktop app's own command names and
arguments, so the app forwards what its window asked for as it is. Each
request gets a thread, so a slow `git status` never holds up a keystroke. The
desktop's first line on every connection is a `hello`.

**The relay** carries those lines between the two. Each end keeps one
connection to it, and a desktop opens a sealed session to a machine over that.
Both ends prove with the account's keys which device they are, so the relay
can neither read a session nor open one. [Who may open a
machine](#who-may-open-a-machine) has the terms.

**The hub** stands between the daemon's core and its clients. Answers go only
to the client that asked, under the id it gave. The hub numbers events and
sends each to the clients that follow it. It keeps up to 4 MB or ten minutes
of events to send a client what came after a number it names. Each pty
keeps its last megabyte of output with the running byte
offset; the client that started a pty hears it from the first byte, and
`pty_attach` sends any other client the bytes from an offset, then the live
ones. Nothing the hub sends waits on a client: each has a queue drained by a
thread of its own. A client with 4 MB waiting is sent no more of a pty's bytes
until it has drained, and then the rest from the ring, so a terminal that
prints faster than the link carries skips ahead rather than slowing down. When
a pty ends, a client still behind on it is sent, ahead of the end, as much of
the last of its output as leaves no more than 8 MB waiting. One that falls 16
MB behind on events is cut off, so a client that stops reading never holds up
an agent. Answers do not count towards that, since a client may ask for the
histories of many long conversations at once: past 16 MB of them waiting, the
next waits for room, and the client is cut off only when it has taken nothing
for two minutes.

A regular `hello` on a new authenticated session detaches that device's
previous regular client and discards its queued traffic. Opening a session
alone leaves the client attached. Updates, identity probes and record
checks run alongside it. A broker renewal keeps the same session.

A session waiting for a greeting expires after 30 seconds. An identity
probe has 30 seconds from its greeting. An update has five minutes and
another 30 seconds for the reply. Traffic from the host does not extend
these limits. On expiry the host detaches the client and discards its
queued traffic.

**The connection** is the near end: calls that block for their answer, events
to a callback, and a pty's bytes to the output attached for it. Bytes that
arrive before anyone attached are kept until they do. When the session goes
away the connection can be opened again over a new one, and picks up where it
was, as [below](#when-the-connection-goes-away) describes.

**The router** reads a path or id: plain means the core here,
`chord://<machine id>/…` or `chord://<machine id>#pty-1` means the connection
to that machine, opened the first time it is named. What has no path to route
by, a session's title, the end of watching, is asked of every open connection.

### Cloning a repository

A desktop looks for `cloneRepository` in the greeting's `can`. Without it
the machine can still open folders. The desktop uses `clone_repository`
here and over the relay, with an `op` that names the work. Over the relay,
both project creation and cloning require a computer in the host's
verified device list. Both reject invisible formatting characters in folder
names and reserve `.git` and `git~1` in any letter case.
Git and SSH run on the machine that will hold the
checkout, with its login environment and SSH agent.

The desktop asks for an `inventory` of the remotes of repositories the
machine holds sessions in. It combines those with open projects and the
live project lists of other computers. The latest session time on each
list dates the project’s last use. Projects with no such date come last. A missing entry means Chord
has no record of a copy there. It does not search the disk.

- `parse` reads an HTTPS or SSH address, including the scp form, or
  `owner/repo` for GitHub. It gives the host, path, normalised remote and
  both addresses.
- `check` asks Git for the refs without fetching objects. It tries the
  given transport first and falls back to the other on failure. Git's URL
  rewrites apply. Only SSH and HTTPS are allowed. The answer gives the
  readable URL, a refusal with Git's diagnostics stripped of credentials,
  an unknown or changed server key, no answer, or no Git.
- An unknown key comes with its host, port and SHA256 fingerprint. The
  answer says whether it matches a published key where Chord has the
  forge's fingerprints. Even a match needs approval. `trust` checks again
  and adds only the matching key to the user's known hosts. A changed
  key stops the check.
- `check` and `trust` take an optional parent folder in `path`. Pass the
  same parent to both so Git applies the folder's SSH command and URL
  rewrites as it does for the clone. SSH can reuse a shared connection.
- `publicKey` gives a public key from the agent or a usable default
  identity, including its comment. A locked identity gives a `locked`
  answer with the public key when available. On Unix, `permissions` gives
  the path of a private key that other users can access. With no identity, `makeKey`
  creates an Ed25519 pair without a passphrase. The private key stays on that machine.
- `target` checks the named folder under the chosen parent. It can be
  absent, the same repository or something else. `start` takes the
  parent, name, URL and optional project subfolder. It returns a job
  with the checkout path and the project path to open on success.
- `clone_progress` reports the job id, paths, percentage and state,
  including the final result. `jobs` gives running and recent jobs in
  this run of the core. Closing a window or losing the connection
  leaves the work running while the core lives. `cancel` names a job
  by id. The window remembers which jobs it started and their machines.
  When a start reply is lost, the window looks for a new job at the
  chosen destination with the same normalized remote. A clone started
  elsewhere does not open a project here.

For a move or a new session on another desktop, Chord looks for an open
project with the same Git remote and folder within the repository. When
the local list has no match, Chord asks the destination for its open
projects. Chord tries matching folders in order, skipping only those
that no longer exist. A connection failure or another error stops the
operation. With no open match, Chord checks for a matching checkout under
the last known clone parent on that computer, or its home folder. It
checks access before cloning and leaves trust and changes of destination
to the dialog. The move waits until the project opens and
passes its folder as the receiving computer names it.

Git checks out into a private staging folder beside the destination.
It skips submodules and runs no checkout hooks. Git uses the user’s
templates and fetches LFS content as in a regular clone. Only a
finished checkout moves into place, and only while the name is free.
Cancellation and failure remove
the staging folder. An interrupted core can leave a hidden staging
folder behind. The next core reports the interrupted job as failed and
names the folder. A daemon with an active clone declines retirement.
An ordered shutdown cancels clones and waits for cleanup.

## Messages for a machine that is away

A phone can leave a message in the account for a machine that is asleep or
out of reach, where the account service offers it. Every machine the
account's other devices may open collects them, a desktop and one with no
window alike, and says so in the account's device list. The service can't
read them. How a machine
[takes one and gives it to the agent](../integrated.md#messages-left-in-the-account)
and [what the phone shows](phone.md#messages-left-in-the-account)
are described there.

## Who may open a machine

A device of the account may open a machine when the device list shows it with
a certificate under the account signing key the machine trusts and no removal
the machine holds names it. The machine reads the account's signed removals
itself, verifying each statement's chain and signatures, keeps what it
read in `~/.chord/remote/removals.json`, and refuses a removed device
whatever the device list says, closing its sessions at once. When another
device says it holds a removal the server does not give this machine, or a
different one at the same place in the log, the machine accepts no session
until the log it reads holds what that device holds, also after a restart.
A machine that collects messages from the account reads the removals for that
too, and keeps them in `~/.chord/remote/mail-removals.json` before it takes
any message. A removal it has read once stands, also when the server leaves
it out later.

A device that removes another, or signs itself out, signs a removal that
continues the log it holds. It keeps the signed removal before sending it,
sends the same one again while the log stands where it did, and holds one the
account took whatever the server's log says later. A kept one the account has
not taken is sent before another is signed, also when the device it names is
no longer listed. While the account does not take it, when the server's log is
not the one the device holds, or when that log leaves out a removal another
device holds, the device is removed at the server without a signed removal,
and the other devices learn of it from the device list.

A machine that joined after the account rotated its signing key cannot verify
the removals signed under the keys before it. Until it has read one it can
verify, it checks only that such a statement continues the log, reads on past
it, and refuses the device it names. After one it can verify it takes no
statement it cannot, since a rotation certifies every device again. What a
device named only by such a statement says it holds still counts.

A server could make such a statement up. With it, it can keep a device from
opening the machine, or leave the machine with a log that differs from the
other devices', so that it accepts no session. It gains no access. Signing the
machine out and in again reads the log from the start.

Every device of the account answers a check of record versions on the same
terms, whether it lets itself be opened or not. A check is a session through
the relay in which another device asks which version of some records this one
has read from the account. The device answers once and closes the session. A
computer names each record back with no version, which says it does not follow
that kind of record; a phone gives the highest version it has read of the
projects, sessions, look and themes it follows, 0 for one it does not hold,
and no version for any other kind. A device that does not let itself be opened
refuses every other session at once, saying so.

Each machine saves the signing keys from its first verified device list
after setup or upgrade. It trusts that list as it stands. A new sign-in
adds only this machine. Making or verifying a new account key refreshes
the list from certificates signed with that key. Until the list can be read,
the machine keeps its previous signers and excludes known removals.
A change hidden by the
service goes unnoticed until the machine sees it. To follow a new account key, the machine checks every
step after the key it already trusts. Each step needs two signatures, one from the preceding
account key and one from a device the machine already knew and has not seen
removed. A certificate supplied with a new key cannot authorize that key.

The machine keeps the removals it holds across a change of key. When it cannot
verify a step, it closes its connections and waits for
[setup](settings.md#chord-account). Sync resumes automatically when a later
read verifies the change or matches the trusted key, epoch and saved key history.
A machine joining with the
current key starts there and needs no proof for earlier steps.

A device that asks for a version check, as every device answers for the
account's sync, is answered that the machine holds no version of any record,
since `chord-remote` syncs none, and its session is closed. A check is not a
client of the hub.

## The daemon that stays

The daemon keeps a machine's sessions and terminals running between
connections. A connection going away is one client leaving: an agent goes on
with its turn while the laptop that started it sleeps, and the window picks it
up when it connects again.

### How it is started

The service that `chord-remote sign-in` installs runs
`chord-remote daemon --service`. That daemon never ends for being empty, and
when it does end, for a restart or `daemon_retire`, the service starts the
build on the disk in its place. While the machine is signed in it keeps a
connection to the relay.

The daemon keeps its socket, its locks, a record of itself (its pid, an id for
this run of it, its version and its protocol range) and its log in `run` under
the app's folder on the machine, `~/.chord/run`. That folder has to be the
user's own and not a symlink, and is closed to other users. Where its path is
too long for a socket, the socket is in a folder of the user's own under
`/tmp`, named for the user and the home, whatever `TMPDIR` says, so every
login finds the same one. How each start went is noted in the daemon's log,
which is the first place to look when a machine will not connect.

`chord-remote serve` speaks the same lines on stdin and stdout, for a program
on the machine itself. It is a front: it reaches the daemon on its socket and
copies bytes both ways until either side closes. When no daemon answers, it
starts one, through the service where that is installed and otherwise by
itself, in a session of its own so that the login that started it ending does
not take it along. Two fronts at once start one daemon: a front holds a lock
while it starts one, and the daemon holds another for its life. A front waits
at most thirty seconds for the daemon it started. A hello that does not ask
for the daemon gets the core run in `serve`'s own process, which ends when
stdin does, with every session it was running; on Windows `serve` always runs
it so.

A daemon that a front started, or that was running when the service starts,
holds the daemon's lock, and the service's daemon waits for it to end.
Meanwhile it asks that daemon every 30 seconds to host over the relay, which
it then does, so the machine stays open to the account's devices.

Only a process of the same user may connect to the socket: the daemon asks the
operating system for the uid at the other end of every connection and closes
any other.

### What a connection is sent first

The hello may name the run of the daemon and the number of the last event the
client heard. Where that is this run and the hub still holds what came after,
the client is sent that first and then what is live, and the answer says it
resumed. Otherwise the answer lists what runs, the integrated sessions with
their conversations and the ptys with the offsets their rings hold, so the
client catches up from the sessions themselves. The answer always carries the
run's id and a `seq`: the events sent after the answer follow on from that
number. It is where the client resumed from, 0 for the first client of a run,
which is sent every event from the run's start, and the latest event
otherwise. The answer also lists the other clients connected, by the name each
gave. `chord-remote status` and `stop` are not clients: they neither take that
first replay nor count as connected.

`hello`'s answer says `machine`, the machine id, and `account`, the account it
hosts for. Its `can` names what the Chord there can do that a client could not
tell otherwise, such as a parameter an older one passes over. Beside the answer, accepted or refused, an `about` says how the
daemon was installed: `brew` where Homebrew put it there, `relay` for any
other build while it hosts over the relay, since `chord-remote update` updates
it, and `script` otherwise.

### Project reports

A desktop or server keeps a separate list of open projects for each
client id in the greeting. A new report replaces that client’s list,
including when it is empty. A client without an id has a list for its
connection. Plugins and conversation permissions use the combined list.
On a desktop, phone starts and incoming moves look for projects open in
the local window.

A dropped connection leaves the list in place. A returning client with
the same id keeps its list until it sends another report. Once a client
has been absent for twelve hours, Chord drops its unused projects at
the next periodic check. A running conversation keeps its project and
the main checkout of its worktree until it ends. This applies on both
desktops and servers.

### The idle limit

With nobody connected, an integrated session that is not at work stops once
twelve hours have passed for it, counted from the later of the moment it was
last at work and the moment the last client left. At work means a turn runs or
is coming, a command of the user's runs or waits, a subagent works or the
conversation is being compacted; a session waiting on the user's answer is not
at work. A terminal at its shell prompt closes after the same twelve hours,
and one running a command is never closed by it. An agent run in a terminal
rather than integrated is at work whenever it writes output or is written to,
and closes by the same rule once neither has happened for the limit. A
terminal is hung up on first, and killed outright with its process group where
it is still there a few seconds later.

A client may ask for a longer limit in its hello, and the daemon keeps the
longest any client asked for. A client that connects afterwards hears an
`idle_stopped` event for each session and terminal the limit ended, or finds
them listed in the hello's answer, and the window says on each row that it was
stopped after the limit. On reconnect the window takes the standing
questions from that machine. An idle stop keeps a conversation's question.
An answer sent from a phone while the window was away clears it. The
first turn that asked identifies the question. A change of wording keeps
that identity. A new question after an answer can alert the desktop even
when it has the same words.

With nothing running and nobody connected for ten minutes, a daemon the
service did not start exits.

### Stopping it

`chord-remote stop`, run on the machine, stops the daemon and every session
and terminal it runs. On a machine signed in to the account, the service then
starts the daemon again with nothing running; `chord-remote sign-out` is what
stops it for good. `chord-remote status` says whether it runs, and when it
does, its version and protocol range, how many clients are connected, how many
sessions and terminals it runs, and its idle limit. From the desktop, Stop
sessions in the menu of any project on the machine stops them all there, as
[below](#when-the-connection-goes-away) describes.

### Logging out on Linux

A user's systemd services stop when the user logs out, unless lingering is on.
Signing in asks to turn it on; it can also be turned on by hand:

```
loginctl enable-linger
```

Without it the daemon and its sessions end when the last login to the machine
ends, and the desktop's next connection finds a new run of the daemon and
shows those sessions as ended while it was away.

### Updating it

`chord-remote update` replaces the binary with the latest release of its
channel, or the one `--version` names, after checking its digest, and restarts
the service, asking first when sessions run. The beta channel takes the newest
release, pre-releases included, and the stable channel the latest stable
release. A binary follows the channel `--channel stable` or `--channel beta`
names, or else the one kept from its last update, or else beta for a
pre-release build and stable for a release; the channel is kept after each
update, so a beta build that updates to a stable release stays on the beta
channel.

A desktop asks for the same with Update there, which asks first since it stops
what runs there: it opens a session to the machine and sends a `hello` with
`update: true`. Whatever protocol either end speaks, the host answers it
itself rather than handing it to its hub: it puts the latest build of its
channel in place, answers `{ updated }` with that version, `{ current }` with
its own where it already ran the latest, or why not, such as Homebrew keeping
it, and once updated ends the daemon for its service to start the new build.
It runs one update at a time: one asked for while another runs, or before the
daemon has ended for it, is refused. A desktop opened through the account
updates as the app does, and refuses such a `hello` at once, saying so.

Homebrew and the install script replace the file and leave a running daemon as
it is. It goes on running the older build, its sessions untouched, until it
ends; `chord-remote stop` ends it and its sessions, and the service then
starts the new build. A `serve` of a newer build that finds an older daemon
running nothing asks it to exit and starts the new one in its place.

The answer to a `hello` says when a newer build waits on the disk:
`about.waiting` holds its version, and `about.running` the conversations and
terminals the daemon runs, which a restart stops. Over SSH, the `serve` that
answers compares the daemon's version with its own, and its word stands over
the daemon's. Through the relay, the daemon compares its own version with that
of the build at the path its service starts, which it asks for its version
again only when the file there changes. A build there that is older, the
same, missing or says no version waits for nothing.

The desktop then says an update waits on the machine and offers Restart. Once
nothing runs there for the window, it asks the daemon to step aside, which the
daemon does only where it runs nothing itself, and is asked again after the
next thing there ends. Restart asks first, then opens the machine again with
a `hello` that has `restart: true`: over SSH the `serve` stops the older
daemon and every session it runs and starts its own build in its place, and
through the relay the daemon stops what it runs and ends. Either way the
service starts the build on the disk and the desktop connects to it again.

The conversations that ran there stay on record through a restart, to be
resumed on the new daemon; the shells there close. A turn the restart cut
goes on by itself once the machine is back, where the desktop stayed open
meanwhile; see [after a restart](sessions.md#after-a-restart).
After Update there that holds for the projects opened through the relay. In
a project of the same machine opened over SSH, the desktop sees only that
the connection was lost, and a turn the update cut waits for the user.

## Versions

The desktop and the daemon each speak a range of protocol numbers, kept apart
from the app's version. The first request on a connection is a `hello` with
the desktop's range; the daemon answers with the highest number both speak and
its own version. When the ranges do not meet, the daemon refuses with both
ranges and the side to update, and the desktop shows that and does not
connect. How the numbers change from release to release is in
[releases](../release.md#the-protocol-between-the-desktop-and-the-daemon).

When the ranges do not meet, the machine's rows stay dimmed and say what is
needed, since its sessions cannot be used from this app, and an opened session
says why where its composer was. The machine's row in Settings says what to
do:

- **Needs an update.** The daemon is too old. The row shows `chord-remote
  update`, the command to run there, with Copy, Update there and Try again.
- **Needs this app updated.** The machine runs a newer Chord than this app,
  so Chord here is the one to update.

A machine that connects but runs an older release than this app says Update
available in its row in Settings, and offers the same `chord-remote update`
and Update there under it. Releases are ordered as semantic versions, a
pre-release before its release, so 1.0.0-beta.22 is older than 1.0.0-beta.24
and both are older than 1.0.0. A desktop reached through the account updates
itself as an app and refuses Update there, so its row says to update Chord on
that machine instead, without the command or Update there. The app tells one
apart by its answer to `hello`, which says how a daemon was installed and says
nothing of it for a desktop, or by its refusal of Update there. It keeps which
machines are desktops across starts, by device id. A desktop that was never
opened from here is offered Update there once, and its refusal changes the row.
A machine on this app's release or a newer one says Up to date. One whose
version is missing or does not read as a version has no such word.

The daemon follows the desktop’s [data migration](settings.md#an-install-from-before-chord).
It does so when the install script puts it there, when it is asked with `chord-remote migrate`, and whenever the daemon starts. When the move cannot finish, `chord-remote migrate` says why and exits with an error.

## When the connection goes away

The desktop asks for the daemon, so a connection that drops ends nothing on
the machine: its sessions and terminals run on there. The desktop tries the
connection again at once, then after 2, 4, 8, 16 and 30 seconds, and every 30
seconds after that. It tries again at once when the computer wakes, when its
network changes, and when the user presses Try now. While the computer has no
network at all it waits for one rather than trying.

A connection that dropped while the computer slept often still looks open when
it wakes. So on waking the desktop asks every connected machine to answer
within 5 seconds, and takes one that does not for lost, which starts its tries
at once. A system says it woke before it has joined its network, so the asking
waits up to 30 seconds for a network, and then 3 seconds more; with none by
then it asks nothing. macOS says when it wakes. Linux and Windows say nothing
an app can hear without more privileges, so there the desktop looks at the
clocks every 5 seconds and counts a look that comes 10 seconds or more late as
a wake. That hears a wake up to 5 seconds after it, also takes the clock being
set forward for one, and cannot tell a wake the system made for upkeep from
one with a user at it; an extra check of the connections is all either costs.
Choosing a machine that was let go of in the picker tries it as Try now does,
and keeps trying if that first try fails.

Each try opens a new session and sends a `hello` naming the daemon's run it
was connected to and the last event it heard. When the daemon is the same run
and still keeps every event after that one, it sends them, and each terminal
is sent its bytes from the first one the window did not have: the window
carries on as if nothing had happened, a reply that was streaming included.
Otherwise the daemon answers with what runs there. Each conversation still
running is read again from its snapshot and its transcript, as after a reload,
which loses the part of a reply that was streaming and not yet written down;
the one on screen says "Read again from" the machine where its thread was
redrawn. A session or a terminal that is no longer there ended while the
window was away, and its row says so, or says it was stopped by the idle
limit. Git status and the project's details are read again either way.

A terminal's bytes may have moved on further than the daemon keeps. The
terminal is then reset, put back into the modes the program had set before the
kept bytes start, such as the alternate screen, mouse reporting and bracketed
paste, and given the bytes from the oldest kept, starting at a point between
two escape sequences. A line atop it says the earlier output is no longer
kept, until the user types in the terminal. A terminal that falls behind its
own output while connected, such as one printing a large file, is reset the
same way but says nothing. The modes put back are those named; the scroll
region, origin mode and a line-drawing character set are not, so a program
that set them draws plain letters for its lines until it next redraws.

While a machine is out of reach its rows are dimmed and say Reconnecting, the
conversation stays readable but takes no message, its terminals take no
typing, and the changes pane is dimmed. After the first try fails, a line
under each of the machine's projects says it cannot be reached, when the next
try is, and offers Try now. The project's menu holds Disconnect, which closes
the connection, leaves everything running there and stops trying until the
user connects again, in later runs of the app too.

Stop sessions asks before ending all agents and terminals on the machine,
across every project, including those started on the machine itself. The
question counts the agents and terminals the machine reports, even when
this window has none open there. With nothing running, the dialog says so
and offers only OK. When the machine cannot report what it runs, as on an
older version, the question warns that everything running there will stop
without giving a count.

When the question gives a count, the machine checks the list again on
confirmation. A new session or terminal, even one that took the place of
another, brings up the question again before anything stops. Anything
started after that check keeps running. The end message on the machine
names the computer that asked for the stop.

### Quitting or closing the window

Quitting or closing the window leaves work on other machines running by
default. The question counts only sessions working or waiting on you and
busy shells that this computer started. A desktop host and a daemon both
check the client id recorded when each run started. Runs without a known
starter and runs started on the host or by another device stay out of the
count. The daemon's [idle limit](#the-idle-limit) still applies.

The optional stop names those runs by id. The host checks the ids, its own
process and the starter again. A new run, even in the same conversation,
keeps running. After a host restart the named runs are already gone.
Work stays running on a machine that does not answer the count. The
question suggests an update only for a host that lacks this kind of stop.
When a stop goes unanswered for 10 seconds, the question stays open.

### Reconnecting to the relay

The desktop, phone and headless host ask the account service for the
relay address on startup, on reconnect after a drop or failed setup, and
before scheduled renewal. Each lookup has a five-second timeout. The
scheduled lookup runs in the background so sessions can keep carrying traffic.

When the account service supplies a relay ticket, the device uses it as
the MQTT password. The ticket opens only the relay and stays in memory.
Tickets and account access tokens both last 15 minutes. Each device picks
a ticket renewal time between 12 minutes 45 seconds and 12 minutes 59
seconds from the start of the request. Time asleep counts. The device
keeps the old connection while opening the new one.

A successful `on` answer without a ticket allows the device to use its
access token, including when the service stops issuing tickets. A failed
lookup, `relay_unavailable`, a broker refusal or an expired ticket never
grants that permission.

On wake or a network change the desktop and phone immediately try the
current address, then check it in the background. A stalled upload can
also trigger a takeover. Before reusing a ticket the device checks that
it is still signed in as the same device. Once renewal is due, it waits
for a fresh answer before connecting. A lookup already in progress can
supply that answer. Reusing a ticket never extends its life.

A lookup failure leaves a working connection open. A ticket can still
open a connection before its renewal time, including while the device
waits to retry discovery. A broker refusal with a ticket prompts one fresh
lookup and connection attempt before the normal retry delay.

After `relay_unavailable` the device waits at least `retry_after` seconds.
A random delay on top grows with each failure up to a total of about one
minute. A longer service minimum still applies. Waking or changing networks
cannot shorten that wait.

For other lookup failures a device with a saved token-based address waits a random
2.5 to 5 seconds before asking again. Each failure doubles that range up
to 2.5 to 5 minutes. With tickets or no usable fallback the delay grows to
30 to 60 seconds. Asking to look again, waking or changing networks can
end these waits early. A successful lookup resets the delay. Broker
connection attempts keep their own backoff.

A change of host, port or WebSocket path sends the device to the new
broker. Once connected, a host sends session closes through the old
broker so clients can stop waiting for replies and reopen. The old
connection drains in the background with a one-second timeout. A desktop
or phone that moves ends its outgoing sessions and marks computers offline.
The device announces its new connection and asks every peer to answer.
Only a renewal on the same broker can be announced as uninterrupted.

Two devices can reach each other only once both are on the same broker.
Each renews on its own schedule, so they can be apart until both have
renewed. To move an account promptly, disconnect all its devices
from the old broker after changing the address.

While a machine is out of reach for a reason the relay knows, its rows say so
in place of Reconnecting, and the line under its projects says why from the
first try: Asleep, with when it was last seen and that its sessions wait
there; Offline, with when it was last seen; Not open, with where to turn
opening on there; or Relay off, when the relay is off for the account, wants a
newer build or this app is signed out, with Settings to see why. Its composer
and terminals say the same. The Asleep and Offline lines have a close button:
a line closed stays away, in later runs of the app too, until the relay lists
the machine as there again, and a later spell asleep or offline shows it anew.
Its rows and its name beside the project stay as they were, and the machine
can still be tried again from Settings › Your machines. A machine the relay
lists as there is tried and shown as any other. The moment the relay hears an asleep or offline machine
again, its connection is tried at once rather than after the wait between
tries.

The broker can announce the old connection's end just before the replacement
announces itself. A device opening or holding a session waits up to two seconds
before marking the peer offline. A verified announcement with a higher
connection number cancels the wait.

A new connection can belong to the same daemon or to a new one that
has no record of the session. The desktop probes each session with a
`ping` when the peer announces a new connection, except when the peer
reports an uninterrupted ticket or access token renewal. The opening
device also probes its sessions on return to the foreground and after its own renewal.
The first request on a new session always precedes any probe so the host
can recognise the greeting.

The wait for an accept starts when the client publishes the open. A slow
read of the device list can delay publication. A request that times out
in that queue gives no evidence about the connection.

Two consecutive timeouts within two minutes opening the same peer on the
same connection can trigger a renewal. The accept, a watch or phone
greeting, the initial list and the ping after replay all count. Delivery
of fresh session data from another peer on that connection during the
attempt rules out renewal. All peers share a delay between renewals for
these timeouts. It starts at 30 seconds and doubles to ten minutes.
A successful open clears that peer's failures. It resets the shared
delay only for the peer that triggered the last renewal.
A timeout on a replaced connection cannot renew its successor.

A ping waiting ten seconds in the queue ends the session. While a broker
check blocks publishing, its own deadline applies. Each confirmed upload
batch or renewal gives a queued ping another ten seconds to leave.

The wait for an answer starts when the client first hands the frame
that completes the ping to the relay writer. A replay does not restart
the wait. The client allows ten seconds for newly delivered data on that
session. Duplicates, repair controls and frames waiting for a gap do not count.
After a foreground check the client needs the reply to that particular ping.
Returning to the foreground again while the reply is pending keeps the
same ping and its answer deadline.
Each frame delivered in order on that session gives the reply another
ten seconds, since other output can be ahead of it in the queue.

Without an answer the session ends and the client reconnects. A daemon that kept its sessions can resume them. With a new
daemon the previous runs show as ended and can be resumed.

Relay connections start with no subscriptions. A data frame published
between the broker taking over a connection and the new subscription
reaching it goes to neither connection. The old connection may also
have unsent frames. Each device announces its new connection first and
replays the last three seconds of session traffic. Peers that hear the
announcement replay what they sent that device in the same window.
Replay precedes queued traffic. A sender changing its own connection
replays in order. When the receiver reconnects, the sender starts in
order until 1.9 seconds remain, then sends the latest 650 milliseconds
before the middle. This covers short subscription gaps before the
receiver times out and keeps each part in order. The receiver delivers
each frame once in counter order.

Replays and requests for missing frames share a queue of at most 800
frames and 4,096,000 bytes per sender. Repeated reconnects skip copies
already waiting. A request for a queued frame moves it to the front.

The client ends an upload batch as soon as its frames total at least
64 KiB. It checks the broker once the batch leaves the socket writer. It subscribes again
to its own topic and waits for the broker's reply before draining more of
the queue. This confirms progress on that connection. Only the receiving
device can confirm delivery of the frames. The batch stays available for
replay during this wait and for three seconds after the reply. Its bytes
and publishes count against the next second's pace from the reply.

After six seconds without progress writing the upload, the client tries
a fresh connection once. When the check has also left the writer, the
socket can still have the whole batch buffered. The client then allows
at least the time to send the batch at 10 KiB/s plus one second for the
reply. A takeover replays the unconfirmed batch ahead of later traffic.
Another automatic attempt needs a broker reply first. Thirty seconds
without upload progress ends the connection.

A daemon its service stops or restarts, or that is stopped with Ctrl+C,
closes its sessions over the relay first, saying it is quitting, so each
desktop attached shows the machine's Chord quit at once.

A window that opens or loads while a machine is out of reach asks the desktop
where it stands, so it shows the machine as Reconnecting or Disconnected from
the start.

### Frame repair

Phones and desktops offer `frameRepair` in their greeting, and a machine
accepts it in its answer. When both do, each side
acknowledges the contiguous frames it has read and requests the first
missing one. For streamed output the receiver waits 250 milliseconds
from the first arrival and acknowledges all contiguous frames received
by then. A gap shortens the wait to at most 50 milliseconds. A client
acknowledges a completed reply promptly so the receipt can leave before
the next upload. The sender retains the original sealed frames until
acknowledged, up to 256 frames or 4,096,000 bytes per session direction.
The oldest leave first. A requested frame goes ahead of new traffic at
the usual pace.

Controls use the session’s authenticated data frames with the high bit of
the counter set and their own increasing sequence. A repeated or older
control has no effect. Controls travel outside the ordered stream and need
no acknowledgement. After one second without another publish, a
sender still awaiting acknowledgement can report its last counter up to
three times. This exposes loss even at the end of a reply. A gap exposed
by later data ends the session after two seconds without advancing the
next missing counter. The receiver holds at most 256 frames and keeps
each for at most four seconds. A peer without repair uses only the
renewal cache, and a loss of about 0.65 to 1.6 seconds near the full
sending rate can end its session, which then reconnects.

A connected host allows 20 seconds for a sign of life after it publishes
the first unconfirmed frame on a session with repair. An advancing
acknowledgement or new ordered data from that client restarts the timer.
Fresh authenticated frames on another session of that device can extend
the deadline up to one minute from the last progress on this session.
Confirmation of all outstanding data stops the timer. The host processes
waiting frames before cutting a reader. A new host connection gives
outstanding data a fresh window for replay. While disconnected the host
holds each session for up to 20 seconds. It ends the session sooner if
more than 256 frames or 4,096,000 bytes are waiting for that session.

Each unanswered interval allows at most 800 units, counting each frame
in blocks of 5 KiB rounded up, including repairs and replays. The host
pauses while there is too little room for a full-sized frame. Other
sessions can still send. Acknowledgements and gap requests can pass
queued upload parts after the current batch clears.

On expiry the host drops that reader and its queued frames. The agent
continues locally. The host remembers up to 64 sealed closes until the
original sessions reach their 24-hour limit. The host can resend a close
when the device announces itself, opens a session or sends an authenticated
frame on a cut session. Each close goes at most once per 30 seconds and
at most three times in total. The host forgets the device’s closes when
it answers on a new session. Removal, identity changes and sign-out clear
the relevant records.

A client using repair also probes after 15 minutes without session data.
It waits ten seconds from publication for a reply before reopening and
requesting missed events or a fresh snapshot. Without repair the ordinary
session lifetime of up to 24 hours still applies.

## When the app opens again

Conversations on another machine are taken up again by their handle, as after
a reload. Terminal sessions and shells there are kept on record with their
pty, and when the app or the window opens they are shown again with what the
machine still keeps of their output, rather than resumed or started anew, so a
dev server left running in a shell is in reach again. A terminal the machine
no longer runs leaves its row to be resumed, and its shell goes. One that
ended there while the app was closed ends here too, with its code.

A machine out of reach as the app or the window opens keeps all of this: its
conversations, terminal sessions and shells wait, saying they are
reconnecting, and are taken up once it is back. Until then no new run starts
for a conversation, so one still running there is never doubled. A machine
whose first connection of the app's run fails is Reconnecting from then on,
with the same tries and the same line as one that was lost, and what waits on
it is taken up when a try succeeds. A machine opening, or being tried, holds
up no other machine's calls.

## Several computers on one machine

Two desktops, say a laptop and a desktop at home, can be connected to one
machine at once, and both act on the same sessions. Each says who it is in its
hello: an id it keeps across its runs, and the computer's name. The name is
for saying who did what, not for trust, which is in the account's keys.

The machine reserves a session's token while it starts. A second start
of a live session gets the id of the run to follow. The window sends
any pending first prompt and outstanding messages to that run once.
Where that run is a terminal, they wait to be typed into it, as
described under [sessions](sessions.md#when-the-session-already-runs-in-a-terminal).
A window restarting its own run waits for the machine to accept the
stop before starting again. Other windows follow the new run by the
same token, even when the conversation changes after /clear.

Closing a row that follows a run started elsewhere leaves the run going.
A run this window started is its own, also when the machine's report of it
arrives before the answer to the start, and closing its row stops it.

Each attached computer hears the events and can make requests. A session
or shell started on one shows on the other, under each project it has open on
that machine, as an ordinary row that is unread until opened; nothing opens a
project by itself. What the other computer did is named where it shows: a
message sent from it reads "from" its name beside the time, an answer to a
question or a permission reads "on" its name, and a session it stopped says
"Stopped from" its name. What this computer did itself is shown as it always
is.

| Both computers… | What happens |
| --- | --- |
| send a message | Both go, in the order the machine took them; the second waits for the turn the first started. |
| answer the same question or permission | The first answer wins. The other's card closes into the answered line, with no error, even when its own answer was on its way. |
| take back a waiting message | Only the computer that sent it can, since its words go back into that composer. Send now works from either. |
| stop, interrupt or rewind | Done once; both follow it. |
| type into one terminal | The bytes interleave, as two people at one terminal. |
| use one terminal at different sizes | The terminal takes the size of the window that last typed or clicked in it, or pressed Fit here. The other draws it at that size, top left, and says it is sized for the window on the other computer, with Fit here. |
| watch files | The machine watches every file either one has open. |

**Plugin actions.** The machine running the plugin routes its
[answers to the user](plugins.md#answering-the-user) to one desktop,
including for older windows. An older remote core that broadcasts those
answers gives the receiving windows no way to tell which one asked.
Update the machine running the plugin to prevent duplicate actions.
[Message authors](sessions.md#message-authors) describe how
other computers and phones learn which plugin sent a line.

**An agent's calls.** The calls an agent makes to the window, such as starting
or messaging another session, waiting on one, asking the user, or the browser
and settings tools, are carried out by one computer only, its conductor: the
computer that started the run, while it is connected, and otherwise the one
connected longest. The other shows the call: the row of a session waiting on
an ask there says "Waiting for you on" the conductor's name, and the step
reads as done from there once it is. When the conductor leaves, its calls wait
45 seconds for it to come back, which covers a reconnect, and are then handed
to the next. A run's board lives in the window of the computer that conducts
it, so the other shows the run's sessions but not its board. Only a desktop
whose hello says it conducts is chosen; a call made while none such is
connected goes to every computer there.

**Stopping and quitting.** Closing a project stops its local runs and leaves
those another device started on a remote machine. Stop session in a row's
menu stops its run wherever it is.
Stopping a run stops it for everyone. A requested stop leaves
[unread marks](sessions.md#what-a-row-says) unchanged on
every device and sends no notification. When a follower has been away
too long for replay, the host checks its last event number. A turn that
finished or a question that arrived in the meantime still makes the row
unread, even when someone stopped the run afterwards. The daemon's
idle limit is separate from a requested stop.

The project's menu says which
other computers are connected, and the
Stop sessions and quit questions say that they are following the sessions too.

## Secrets

A secret given to a session on another machine goes to the daemon there over
the connection and is kept only in that daemon's memory, where its commands
run (see [secrets](sessions.md#secrets)). It is never sent there any
other way. The daemon stopping drops it, and the window reads which names each
session holds again when the machine is back.

## Platform limits

- Harnesses are detected here, not there. The new-session choice offers the
  harnesses installed on this machine; one missing on the remote fails when
  it starts, in the terminal.
- Files dropped on a remote session's terminal type this machine's paths.
- A Windows machine can be opened only while Chord's window runs on it. The
  daemon builds there, but nothing signs it in or keeps it running.

## Trying it without a second machine

`CHORD_REMOTE_COMMAND` names a process to run in place of a session through
the relay, `{host}` replaced. The driver tier sets it to `chord-remote serve`
and opens the test repository as `chord://test/…`, so everything but the relay
runs there.
