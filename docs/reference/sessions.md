# Sessions

A session keeps a conversation and its work together across starts and stops. In a terminal session it runs
in a pty of its own with its own terminal and scrollback; an in-Chord
session has no terminal, and the window draws its conversation instead, as
[sessions in Chord](#sessions-in-chord) describes. A project holds as
many as you start, several
projects can be open at once, and switching between any of them stops
nothing. The sessions you are not looking at are hidden rather than
unmounted. A terminal session is hidden in a way that keeps its box in
layout, so a background session's pty is never resized and never reflows.
An in-Chord session's conversation is taken out of layout while it is
not in front, so a window holding many costs no more to lay out than one
holding the conversation on screen; it comes back where it was left, and
at its foot if it was following it. Each
terminal takes in what its harness draws as it arrives: on the next frame
the window paints, or a moment later when the window paints none, as when
it is minimised or behind other windows. A session that has never been on
screen still has its screen to read, its title and its bell.

Nothing new starts by itself. Opening a project shows what the project has:
live sessions if any and past ones to resume. Opening the app brings back
the sessions that were open when it quit, as described under
[after a restart](#after-a-restart).
The past ones of every open project are read again, in one request per
harness directory and per machine, each time the window comes back into view
and once a minute while it is looked at, so a session run in a terminal
outside the app is there to resume without a restart. A list that has not
changed is left as it is, and a machine that does not answer holds up only
its own projects. A project under [Inactive](#active-and-inactive) is read
on a slower clock, every five minutes while the window is looked at, and
each time the window comes back into view, so a session run in it from a
terminal wakes it; it is read again as it leaves Inactive.

The pane's title row carries two small buttons at its end: the order the
projects are listed in, and a menu with Open project, New project,
Clone a repository and Settings. The command palette also offers
Open project and New project.
Under it sits a field, `Go to a session or project` with the shortcut of go to (in the
terminal look the words take the shortcut's room), which opens
[go to](../focus-model.md#the-palettes), and beside it a button in the accent
that opens the palette's New session, as <kbd>Cmd</kbd><kbd>N</kbd> does in
agent mode, with the project on screen filled in. It asks for the project
first where none is on screen, or where the one on screen is not on the
computer the list shows. With no project open, the list is empty and the
agent pane also offers Open project.

Each project starts with a header: its name, the account it runs under as a
tag when that is not the harnesses' own, and a button that starts a session in
it. Beside that button, while the pointer is on the header, a ⋯ opens the
project's own menu. A right click on the header opens it too. Close
project stands apart below a separator in the colour of a removal.
Closing a project stops its local sessions and the remote sessions
this window started. The header stays in
view while the project's rows scroll under it, until the next project's
pushes it out, and the list's scroll bar is drawn over the headers as it is
over the rows. A hairline separates one project from the next. A new
session from a project's own button or menu opens the palette's New session
with the project already chosen, on one line of what the session starts on
that Enter accepts; see [the palettes](../focus-model.md#the-palettes). It is
the one way a session is started, whichever button or key asks for it.
Nothing else changes until the session starts: the session on screen
stays, the list keeps its order, and the project comes forward with the new
session once it starts, which is when it counts as used. None of the
project's other sessions is put on screen on the way, so none of them
starts. Backing out of the palette leaves everything as it was.

### Choosing a computer

With another computer in your account, a new conversation in Chord has
a machine menu beside its title until the first message, even after a
restart. Chats, workflows, team leads and sessions another agent starts
have no such menu.

Pick a computer to start there instead. The tag shows your choice and
the keyboard returns to the composer. You can keep writing. Send or
Enter holds the message until the agent is ready on that computer.
Cancel or a failed start leaves the draft unsent on the first computer.
When the change succeeds, the list follows the conversation. Chord stops
the empty run it leaves behind, trying again when an unreachable computer
comes back, even after a restart.

The draft keeps its pictures, mentions and project files. The composer
names files from outside the project that stay behind. The new session
keeps the agent, account, model, effort, mode and Reads only. A line
explains any fallback. A missing account you chose explicitly, a wider
permission mode or a missing Reads only restriction stops the change.

Chord matches projects by git remote and folder within the repository.
Among several matches it prefers active projects, then the most recently
used one. The menu names the folder. Chord skips a folder that no
longer exists and tries the next match. Other errors stop the move or
start. When the project is missing,
the menu says which repository Chord will clone first. A server can
start a session where it can open or clone the project. Only a desktop
can [take a moving session](#moving-a-session-here).

Chord uses the last clone location it knows on that computer, or its home
folder. It opens a matching checkout already there. A different folder
of the same name, a host key to check or missing access opens the
[clone dialog](#clone-a-repository). Finish there to go on. Progress and
Cancel appear above the composer. Sessions waiting for the same clone
share it. Closing or cancelling the last one stops the clone.

### Closing a session

A row's own button takes the place of its time while the pointer is on the
row, so it never covers a word of the name. On a session's row it is ×,
which puts the session away and stops nothing, whether it works, is
finished or is unread. A session of your own moves into its project's
Earlier fold, as [what a row says](#what-a-row-says) describes. A finished
session that another one started moves to Done under its starter. Putting a
session away marks it as read, and the sessions it started with it. Its
starter is told nothing, and a line the starter sends brings it back.

A row has no × while its session, or a session it started, asks for
something. Neither has a started session at work, which its starter waits
on, one under the line of its stopped starter, a row already behind the
fold, nor a past session. On the keyboard,
Delete does what × does for the row under the cursor, and nothing on a row
without one.

A line takes the place of the row, saying Moved to Earlier or Moved to
Done, with Undo beside it. Undo brings the session back as it was, unread
if it was unread. On the keyboard, Enter on the line is Undo, and Delete
steps to the next row that can be put away. The line stays until the
pointer or the keyboard leaves the list, or you type to an agent. If its
session asks for something or finishes first, the row comes back in place.
A click on × or Stop session gives the list the keyboard, so Enter takes it
back at once.

Stop session, last in the row's menu, ends the run and leaves the session
among the project's past ones. It is there only while the session runs. It
stops a session on another machine for everyone, also one another window or
device started, and is off while that machine cannot be reached. The line
in the row's place says Stopped, with Resume, which goes on with the same
conversation in the same way of running. The step the agent was in the
middle of is not finished. The sessions it started go on: they stay under
the line while it stands, and become rows of their own once it goes. When
the starter is resumed they stand under it again, with the line of any that
was stopped meanwhile.

Until its machine answers the stop, the row says Stopping and has no ×, and
its composer keeps what you write rather than sending it. In a conversation
drawn in Chord, messages the agent had not taken and what the composer held
go back into the composer when the session is resumed, from the line, from
its past row, from its machine's row or by its starter, until the app quits.
Where nothing was said to it yet there is no past row to resume: once its
line goes, those words go into the composer of the next new session in Chord
you start in that project. What was typed in a
terminal agent's own prompt goes with its terminal. When a stop fails, the
row stays, the session goes on, and the pane says so. All of this holds as
well for a session stopped from the board in the changes pane or by the
session that started it, except that no line takes its place.

Closing a project stops its local sessions, also one a phone resumed, and
leaves running those another window or device started on a remote machine.
An agent stopping a session it started always ends the run.

Closing the session on screen leaves none selected, and the agent pane shows
its empty state with the New session button. No other row takes its place,
since a row left from the last quit would start as soon as it was on screen.
Closing a session that is not on screen changes nothing on screen. The same
holds for a session its starter stops and for one Chord puts away.

Closing a session also closes the browser tabs it owns; see
[browser](../browser.md#whose-tabs-they-are), and the shells opened beside it;
see [the terminal panel](layout.md#the-terminal-panel). Closing a session
or a project whose editor tabs hold the only copy of unsaved edits asks
first, at the top of the pane; see
[the editor](../editor.md#nothing-unsaved-goes-unasked). So does closing one
while a shell that goes with it has something running, naming what runs.

Stopping a terminal ends its process and clears the id. Resuming just after Stop gives the old process up
to two seconds to exit before Chord tries again.

The terminal view itself sends no signal on teardown. On shutdown the
pty master closes with the process and the harness sees SIGHUP.

Picking a session in another project brings that project forward. A
session that hangs under the session that started it, in another project,
is drawn there. Picking it
uses the starter's project, and while it is on screen the starter's project
is the one on screen, for the pane and the [palette](../focus-model.md#the-palettes)
alike. The project it runs in stays where it was in the list, and the
changes pane, the terminal and the window's title still follow it, since
that is the repository the session works in.

Bringing a project forward, by a click on its name, a pick in go to or
opening it, opens no session: the agent pane says no session is open in it,
over New session, and nothing is marked read. The pane lists the project's
sessions to pick one from. A click on its name leaves the keyboard in the
pane with the cursor on that header, so Down walks to a row and Enter opens
it. The one exception is a session already on screen and drawn under the
project, which stays on screen. A project closed while it is in front leaves
the next one in front the same way.

## Collapsing a project

The arrow before a project's name points down when open and right when
collapsed. Click it to hide or show everything under the header. The
session on screen stays there and nothing stops. Hold Option or Alt while
clicking the arrow to do the same for all projects above Inactive. The
header menu offers Collapse or Expand and Collapse all others. Clicking
the name or its dot brings the project forward and leaves it collapsed.

A collapsed project has one dot after its name and tags. An asking
session gives it a ring. Otherwise an unread answer gives it the accent,
then work in progress makes it breathe green. At rest it is green for
activity in the past four days and yellow for older work. The colour
includes past sessions even when another project is in front. When every
session is under Earlier and none asks, is unread or works, the dot is a
quiet grey. A project with no sessions has the same grey dot and the
tooltip says No sessions.
While a machine is out of reach, the dot dims and stops breathing. Its
tooltip names the machine and gives the last known state.

The number beside the dot counts sessions
that ask or have an unread answer, once each. Hover over the dot for
the counts in words. Sessions under Earlier count, as do sessions under
their starter, even when they run in another project. Finished sessions
under Done do not count.

Chord remembers collapsed projects across restarts, and every window of the
app shows the same ones, as with the Earlier lines that are open. Collapsing a project
leaves the folds inside it alone. New activity updates the dot without
opening the project, and so does going to a session in it: while no row in
sight is the session on screen, the project's name carries the mark a
session's row does. Starting or forking a session opens its project.
Switching to a session hosted on another machine picks All or its machine in
the list. [Inactive](#active-and-inactive) follows its own rules.

## Opening and creating projects

Open project shows the system's folder picker. New project opens a dialog
for this computer with the keyboard in Name. In shows the parent folder of
the open project last used on this computer, or the home folder when there
is none. Change… opens the system's folder picker there.

Pick a [machine](#sessions-on-other-machines) under the search field to
open a folder, make a project or clone a repository there. The pane's
menu opens the [project dialog](../remote.md#opening-a-project-there)
on that computer with the action already chosen.
Open a folder starts
at that machine's home. The arrows move between folders and Return goes
into one. Open this folder opens the folder shown above the list.

New project uses the same form and the projects and home of that machine.
Change… opens its folder list at the place shown in the form. When that
folder is gone, the list opens at home and says why. Use this folder
sets the place and returns to Name. Back keeps the place as it was.

Press Return in Name or choose Create and open to make one empty folder
and open it as a project. Chord removes spaces at the start and end of
the name and starts no Git repository. The name must
be a single folder name allowed on that machine. A folder already there
is left alone. Open it opens that folder instead. A file or link with the
same name needs a different name. Escape closes the dialog and gives the
keyboard back to Chord.

### Clone a repository

Choose New project for this computer or pick another machine. Choose
Clone a repository. Type to filter the projects Chord knows about that
have no recorded copy there. You can also give an SSH or HTTPS address,
or `owner/repo` for GitHub. SSH addresses can include a user name, as in
`git@github.com:team/sample.git` or `ssh://git@host:2222/team/sample`.
Leave user names out of HTTP and HTTPS addresses. Never include a
password or token.
Chord removes a leading `git clone`, page fragments and GitHub tab links.
Return picks the highlighted row. A complete address comes first,
using the known project when its repository matches exactly.

Chord checks access when you pick a repository and again when you change
the parent folder. [Git on that machine](../remote.md#cloning-a-repository) tries SSH and
HTTPS. What Git said shows the reason for a refusal. Set up access shows
the machine’s public SSH key to copy to your account, or offers to make
a key when there is none. You can also sign in from a terminal on that
machine. Chord can open a terminal in an existing project there. After
using it, return to New project or pick that machine again to check the
same repository, place and folder name. Without an open project, sign in
outside Chord and choose Try again.

Check an unfamiliar server’s fingerprint before you trust it. Even a
match with a published key needs your approval. A mismatch or a changed
key stops the check. On an unfamiliar key, Return cancels.

Choose the parent folder and the name of the new folder. When the same
repository is already there, Open it uses that copy. To make another,
choose Clone a second copy. Chord suggests a free name. While you edit
the name, a match offers Open it beside the field.

Clone and open starts the copy. The sessions list shows its progress and
lets you cancel. Picking the repository again shows its progress.
Closing the dialog leaves the copy running. Quitting stops local copies
and the close question names them. A clone started by another computer
stays out of this window. The project
takes its place in the list when ready, in front only while the dialog
is still showing that copy. A project inside a repository opens at its
subfolder. After a lost connection Chord asks the machine how the copy
went. Until then Cancel is unavailable. A failed copy shows the reason. Try again checks access and lets
you choose the destination again. Dismiss removes the message.

## Active and inactive

The projects split into two. A project is active while a
session drawn under it is running or waiting for you, while it is the one
on screen, and for a span after it was last there or anything last happened
in it; the span is a
[setting](settings.md#sessions), a week to begin with, and Never keeps
every project active. The active projects are the list. The rest fold
under one row at the foot of the pane, Inactive with how many there are,
closed until it is opened and closed again on the next start. Open, it
lists each with when it was last used, the latest first: `now`, `4m`, `1h`,
a weekday within the week, then `3w`, `2mo`. Past seven of them the rest
stand behind a row that says how many more. Picking one brings it forward,
which is using it, and it is active again, the last of the active ones.
Clicked, it stays where it is, marked, until the pointer leaves the pane or
a session of it is on screen. From the keyboard it moves at once. The pane
scrolls to it. Its ⋯, in the place of its time while the pointer is
on it, opens the same menu as a header's. Its New session does what a
header's does, and the project stands among the active ones once the
session starts.

Move to Inactive, in a header's menu, folds a project under Inactive at once,
whatever the span, Never included. After that only what happens later makes it
active: it is back once it is used, a session under it works, asks or becomes
unread, a turn of one of its sessions ends, or a transcript of its own is
written. A row drawn again, a terminal taken up again after a restart and a
run coming up are no activity. The item is in the menu of every project in the
list, though not under Inactive, nor for the orchestrator's folder, nor for a
project sessions cannot start in. While a session under the project is not at
rest the item is disabled and says why, in a line under its name that stays
readable while the item is dimmed: a session is working, waits for your
answer, or is unread, counted when there are several. A session is at rest
when it is running with no turn under way, nothing queued for it, no question
or permission open, nothing running in its background, no session it started
at work or waiting, and it is not unread. A message that could not be sent is
not queued. A session at rest does not hold the project, whether it stands in
the list or in Earlier, and a terminal session that is still is at rest as
well: filing leaves it running, as the × on a row leaves it running in
Earlier, and anything that happens in it afterwards brings the project back. A
project that folds by itself after the span is held by any running session, at
rest or not. Sessions under an inactive project are counted by quitting, by
closing the project and by the count of running sessions like any other.
Filing the project on screen puts in front, with no session opened, the one
you last used of the other active projects, so none filed or folded comes back
by it. With no other active project none is in front, and the next start puts
the first open project in front, which is active while it is on screen. While
the session on screen hangs under its starter in another project, the project
it runs in is in front but not on screen. Filed then, it folds and the session
stays, with the changes, the terminal and the window's title still following
it. It is active again once it is on screen.

What happens in a project is the user using it, a row drawn under it
changing what it says, and one of its own transcripts being written, which
counts a session run in a terminal outside the app as well. A row left from
the last quit counts through its transcript, not through being drawn again
at the start. For a project filed by hand only what happens in a session
counts, not a row changing what it says. A session that hangs under the
session that started it, in another project, counts toward the project it is
drawn under. A project
whose transcripts have not been read yet, and that nothing else keeps
active, is drawn once they have been, in whichever half they put it.

The order button on the title row is a menu of two, Last used, the latest
first, which is where every setup starts, or Name. By last use the projects
are put in order when Chord starts and when Last used is picked, again as
well. Between those each keeps its place, whatever is used. A project opened
goes on top, and one that leaves Inactive because you use it goes last. Last used is when the user last opened the project or
brought it forward, or started or picked a session in it, from the pane, the
palette or the shortcut that goes to the next session needing them; for a
project with no such record, when one of its own transcripts was last
written. The window putting a project in front as it opens, and an agent
asking to show something in one, is not the user using it. What the agents do keeps a project out of
Inactive but never moves it. When each project was last used is kept in the
window's own storage, as is when it was last filed, and both records go when
it is closed. Filing leaves when it was last used as it was. The
choice of order is kept there too, and Inactive is listed in the same order.
The sessions inside a project are in the order they were last active, the
latest first, running or not. Its past sessions are behind its
[Earlier line](#what-a-row-says), in the same order.

Looking moves nothing. Opening a session, a past session or a project, from
the pane, go to or a shortcut, leaves every row and every fold as it is. The
list scrolls to a row picked outside it, or to its project's name while the
row is folded away. Writing in a session, or its agent working, moves it up
inside its project.

While the pointer is over the pane, or the keyboard is walking its rows,
that waits: what is under the pointer or the cursor stays where
it is, rows still come and go, and the order settles once both have
stopped. The keyboard holds it once it moves the cursor or arrives by the
pane's shortcut, and until it leaves the pane; a click that only leaves the
keyboard in the pane does not, so the order settles as the pointer leaves.
A change of sort applies at once.

On the keyboard the order button and the menu are the first stops on the
cursor path, before the field and the new-session button: Enter opens a
menu, Up and Down walk its items while it is open, and Enter picks. The
Inactive row and what it lets out are on the path like any other row,
Delete on a project closes it, and Up and Down walk the rows in the order
drawn.

<kbd>Cmd</kbd><kbd>.</kbd> goes to the next session that needs you and
puts the keyboard in it. A session needs you while it waits on a question
or permission, or when it finished a turn, ended on its own or rang while
nobody was looking. Questions and permissions come first. Within each
group the session that has waited longest comes first. The shortcut goes to the one
after the session on screen, or to the first when the session on screen is
not among them, and round to the first again after the last. A project
with a session waiting is active by then, even when collapsed. When no
other session needs you, the status bar says so.
While a dialog or an agent's question over the window is up, the shortcut
does nothing.

## After a restart

The open projects are described all at once. Those on this machine appear
together, in the order they had, with their sessions. A project on another
machine appears when its machine answers, at its place among the others,
and its sessions come back with it, so a machine that is slow or gone does
not hold up the rest, nor a folder opened from outside the app. Until it
answers it keeps its place, and its sessions theirs, in what is remembered
for the next start; a project that cannot be reached is left out from then
on. When the project that was in front is one of those still waiting, the
first project open is put in front meanwhile, with no session selected, and
the one that was in front takes its place when it appears, with the session
that was on screen, unless another project or session has been chosen by
then. If its machine cannot be reached, the project in front stays with no
session selected.

The sessions that were open when the app quit come back as rows in their
projects, in the order they had and under the names they had, with nothing
running behind them. Their time and their dot are the ones they had: a quit and a start change neither. The session that was on screen
starts at once, through the harness's resume command, and each of the others
starts when it is selected, so bringing a project forward starts none. With
no session on screen at the quit, none is put there. After an unexpected
end the record can name a conversation the session has since
[gone on from](#going-on-from-the-notes). The row then comes back on the
conversation the session has now, unless the user opened the earlier one by
hand.

A session whose first start failed before it had a conversation keeps its
prompt, workflow, team, role and permission limits. Trusting its folder or
trying again uses that same start. A row whose instructions or limits
cannot be restored says why and offers no retry.

An automatic start uses the conversation the session has now. Where the links
between the session's conversations do not say which that is, the start
waits while the core settles it. The core first looks for the briefing at
the head of each conversation, which names the one before, and then compares
when each last had a message. It reads only that session's conversations,
each from the harness and the login folder recorded for it. One the project
no longer holds, such as an archived one, is left out. One whose harness is
not there or cannot say counts as unread, not as gone. Where the core cannot
say, the project's history can settle it. If neither has within five
seconds, the row stays at rest and starts by itself once it is known.
**Try again** repeats the check. **Resume this conversation** starts on
the conversation the row shows, just this once. It keeps the narrowest
limits of that conversation and the others that could be the latest.
Where another row already has the session's conversation, the row stays
at rest and says that instead, so a session never runs twice. A row whose
links say it is on the latest conversation starts without this check.

What limits a session goes with it to the conversation it has now, and is
never less than what either of the two was held by. It reads only where the
row or that conversation did. Where nothing is known of that conversation,
it reads only if one the session had in between did. It starts in the
narrower of the two permission modes. For a harness whose permissions
[Chord judges](../integrated.md#chord-permission-modes), this is the
selected policy. Reading only can hold the run in Plan without changing
that choice. Where the new conversation has no known policy, the row
keeps its policy or takes the nearest one that goes no further. Where a
harness's own mode is unknown, a row in a mode that cannot edit or asks
before anything changes keeps it. Any other mode sets an upper limit.
The session takes the mode its harness recorded for that conversation
where that goes no further, and the row's own otherwise. On another
harness the mode is the nearest that goes no further, and a session that
could not edit reads only where that harness has no such mode. This holds
in a terminal as in Chord.

The computer running the session keeps the mode or selected policy for
each conversation, even without a window. On the desktop's own machine,
the core knows which window record a choice made on the phone replaced.
A reopened window can then use the phone's choice. A remote server has
no copy of the window's record. When Chord cannot tell which choice came
last, the narrower one applies. For example, a window that kept Plan for
a session on a server can reopen in Plan even after the phone allowed edits.

When the phone resumes a session whose row names no mode, the core uses
the mode the harness recorded, up to the limit the core kept. Where the
harness recorded no mode, the core uses its own record. With neither,
it falls back to the window's saved mode.

As a terminal starts, the core lets go of its record of the harness's
mode. The window keeps the limit the terminal started under until the
terminal shuts down by itself. A terminal that was killed leaves that
limit in place, as does a terminal on a machine whose Chord does not
know of the limit. A terminal does not use or clear a policy Chord keeps
for a conversation. Codex does not report its terminal's last mode to
Chord. After a normal shutdown, its configuration decides the next start.

A session resumed from a phone or another computer is checked the same way,
and starts on the conversation it has now, with the same limits. A machine
with no window starts a session reading only where nothing says whether it
does. That is a precaution of that start alone: it is not kept, and later
starts do not go by it unless reading only is turned on during the run. A
machine with no window lists the session with a reason while a conversation
that may be the latest cannot be read. Chord waits until it can tell which
conversation to resume before starting the session from another device or
moving it to another machine.

A session on this machine that was running when the app quit or stopped
unexpectedly starts again by itself as the app starts, as Resume would,
wherever it is: the one on screen first, then the others a few at a time.
One never prompted has nothing to resume and waits to be selected. A
conversation says in its thread, under what it said before, that it was
stopped for the restart, or for the update when the app came back on a
newer version, with the version. A turn the
quit cut short ends where it stood, its last steps stopped rather than
failed, and its row says Stopped for the restart, or for the update, until
it is opened. A terminal session starts again in its terminal, its row
saying the same when its turn was cut. Shells are not started again.

A turn an update cut goes on by itself. Once the session is back, Chord
sends its agent one message saying that the update cut the turn short and
asking it to go on from where it stopped, looking first at any command or
edit that may be half done. The message shows in the conversation as
Chord's, and goes as any message does, in the mode the session last ran in
and with the same permissions asked for. A session in a terminal is started
with it as its prompt. It is the same for every harness. The row says Went
on after the update until it is opened, or until the session asks something
or has a line of its own to show.

Only a turn the agent was at work on goes on. One that had ended, waited on
an answer or a permission, or was being stopped by the user does not, and
nothing is sent where the user writes first. Where a turn cannot go on,
because the session does not start, the agent is not signed in or it does
not take the message, the row says Stopped for the update with the reason,
and so does the thread.

Chord takes its end as one for an update when a newer version of it is
already in place on the disk as it is quit or closed, as `brew upgrade` or
a Linux package leaves one under the running app, and a newer version is
what starts next. A turn cut by any other end waits for the user: a quit
with the update installed only afterwards, a crash, or a kill. So does one
cut by the installer on Windows, which ends Chord before it puts the new
version in place, and one cut by going over to a newer AppImage, which
Chord does not see while it runs.

On another machine, a restart asked for with Restart or an update with
Update there has the turns it cut go on in the same way, with the window
open on the machine until it is back. Update there does so only for
projects opened through the relay; see
[remote](../remote.md#updating-it).

A project on an unreachable machine stays in its stored place across saves
and restarts. It is listed with its machine's existing offline status and
can still be closed for good. When the machine returns, the project opens
in that place without restarting Chord. A folder the machine answers is
gone is dropped, as a missing local folder is. The project that was in front
at the quit comes forward only while its first attempt has not found the
machine away and nothing has been chosen since. After the machine is found
away, its late return leaves the screen alone, including the session on
screen. The saved front project and session remain the choices for the next
start until the user chooses another.

A new start clears the previous start's error as it begins, whether started
by hand, by a tool or on another machine. Only a failure of the new start
is shown.

A row that came back from an earlier start and was never started since stays as
it was, starting when it is selected. Sessions on another machine run on
there through the restart and are taken up again; see
[remote](../remote.md). Reloading the window starts nothing again: what
the app still runs is taken up where it is. A session closed by hand
before the quit stays closed, and a session whose project did not open
again is left out. A session another session started comes back under its
starter, where it stood among the others, with the starter folded or
open as it was at the quit, and a line sent to it, by the user or by its
starter, starts it in its row. One Chord had put away before the
quit stays put away, one whose work was over at the quit is put away after
the same five minutes as before it, once its starter has heard the result.
One the quit cut off at work stays until its starter lists its end, it is
woken, closed or stopped; see
[orchestrator](../orchestrator.md#when-the-work-is-over).

An initial snapshot alone cannot clear a restored mark. Chord checks
reads reported by other devices and newer records of rows put away.
A read of an older turn does not clear a newer unseen turn. A mark made by
hand also stays when the core reports only the same turn read. An unanswered
question keeps its mark. Restoring several marks together logs their
storage source and count.

A question or a permission request an in-Chord session waited on when the
app quit, updated or stopped unexpectedly comes back on its card when the
conversation resumes, with its options and what the user had picked and
typed, the words of a secret question excepted. The harness that asked
ended with the app, so the card says Chord restarted while it waited and
how its answer reaches the agent: an answer to a question goes as the
user's message, naming each question with its answer, and allowing a call
asks the agent in a message to make the same call again, which then runs
once without asking. A denial says so in a message, and nothing the
restart cut off is ever taken as allowed: only the agent's new call runs.
A secret question can only be declined, since its answer would show in a
message; the user then asks the agent to ask again. A message typed in the
composer instead answers a question the same way, and leaves a permission
unanswered. A card comes back only while the conversation still ends at
the call that asked; one taken up and gone on with somewhere else in the
meantime comes back without it. A call whose input is too long to keep
whole is asked of the user again when the agent makes it again. Before the
app quits or updates while an in-Chord session waits on the user, the
confirm it shows says that what the session asks comes back when the app
opens again; a session in a terminal asks its agent's own way, which ends
with the app, and the confirm promises nothing for it. The cards are kept
on the machine the app runs on, so a conversation reopened on another
machine through the account comes back without them. A session on another
machine keeps waiting there through a restart of the app. Choosing to
[stop it when leaving](../remote.md#quitting-or-closing-the-window) keeps its
question on the host for the next run of the conversation.

A row that was unread when the app quit comes back unread, with the line it
had under its name, whether it went unread by itself or was marked by hand;
a row that was read comes back read. Only an outstanding question at
turn end keeps its line after reading. A mark made by hand comes back
with its rule. This holds for a terminal and an in-Chord session, whether
its harness is started again or the row is left as it was, and for a session
another session started. The local core keeps open rows and unread marks
together as they change. Unread marks have no age or count limit. A mark counts at once in the status bar, on the app's
icon and for the shortcut to the next session that needs you, and coming
back says nothing through the system: what was unread was news before the
quit. What happens after it is news as it would have been before. The
session the restore puts on screen is not read by being put there, nor by
the window being looked at: unread, it waits as a mark made on screen does,
until another session has been on screen and the user comes back to it,
writes to it, or marks it read. An unread row stays even when its process
ends or its conversation goes on from notes. Reading, closing or archiving
the session clears it.

## What a row says

A row's dot is green when the session was last active within 4 days and
yellow when that was more than 4 days ago, whether or not a process runs
behind it, and a row older than 14 days that still shows, because it is
unread or running, is yellow too. It is the accent while the session waits
for you, it breathes while the agent works, and it is a quiet grey once the
session is done or has ended. A ring marks a question, a permission or a
team lead waiting for your approval. These
states win over the colour of the age. The yellow is the
terminal's, so a theme that sets its yellow sets this dot too. In the amber
palette, whose accent is a yellow, it is a lemon instead, so it is never
taken for an unread session. A row's first line is its name and, at the end,
when the session was last active: `now`, `4m`, `1h`, a weekday within the
week, then `3w`. A session is active when you write to it, in the window or
in its terminal, and while its agent works a turn, which a working row shows
as `now`; for a terminal session its hooks report the same. Bringing a
session back, its run coming up or going down, reopening the window, a
window taking up a run already going and moving the row change neither the
time nor the dot, and both come back unchanged after a quit. In All, a tag names the machine a remote session runs on. A child
started on another machine has a laptop icon after its name. Hovering over
the icon shows the machine name. A session on this
machine has no mark. A session
the agent has left a line for, or one that started others, takes a second
line showing the agent's words, in the accent while it asks you, or
for a session that started others what those are doing; at its end is the
model the session runs on, or for a session that started others how many
of them it has not yet heard from, as the
[orchestrator](../orchestrator.md#in-the-panes) describes. The two lines are
laid out apart, so the model never narrows the name. A model is named as
the composer names it: Claude's as they are said, `opus-4-1` as Opus 4.1,
and Codex's by the names Codex's own list gives them for the account,
`gpt-6.2-sol` as GPT-6.2-Sol, or by its id where no list this window has
heard names it. The row's tooltip, the rows of the sessions it started,
a terminal session's header, the settings and the start tool's reply name a model the
same way; what an agent is told, and the model the start tool is given,
stay ids. A Claude Code session's model is the one it was started on,
when the app knows it. A conversation taken up again, resumed whole or
gone on from its notes, runs on the model it last ran on and, in Chord,
at the effort it last ran at, unless the new run specifies another.
The local core keeps these choices without a count limit. When no choice
is recorded, Chord uses the last model it can read from the Claude Code
conversation before falling back to the agent's default. A workflow
supplies its own model. A Codex session's is the one Codex says it runs on
once it is up: the one chosen for it, or where none was, the one Codex's
own configuration names, so a session on Codex's default names that model
too while the composer still calls it the default. A row brought back
after a quit or a reload names that model until the session runs again;
it is started again on the one chosen for it, or on Codex's default. The
[usage log](#usage-log) names the same model. A running session
with neither takes one line, and its dot says what it is doing. A row left
from the last quit with nothing running behind it takes one line too, its
name and its time, the one it had at the quit, or the time of the last turn in its transcript where that is later, as when the session went on outside the app or a turn ended while the window was away; for a row from a version that did not keep a time, that turn's time, or when the transcript was last written where it holds none, unless it
came back with an unread line or a question, as [after a restart](#after-a-restart)
says. A row not active for more than 14 days folds away at once, unless it is unread, running or asking, or a session it started is. Once a project has more
than three rows with nothing running, the first two stand and the rest fold
away. The project's past sessions are folded away from the start. Opening a
row starts its agent, which counts as neither running nor active until
something is said or done in it, so the row stays on its side of the fold.

A row moved into Earlier by its × folds away at once, running or not, one
another session started included when it stands without its starter, and
stays there across a restart or a reload until the session is active again.
Opening it from the fold leaves it there. It keeps its place there when the session takes
another id, as when it goes on as a fresh conversation, goes back to an
earlier message or resumes the whole conversation; a fork is a new row and
starts in its own place. While the session asks, is unread, or a session it
started asks or is unread, the row stands out of Earlier like any other
that needs the user, and goes back once that is over unless the session
was active since the move or you opened it from there. Every window of the app sees the same moves. A row that is unread never folds away, however old it is: it stands
and counts as one of the two until it is read, and with more than two
unread, all of them stand. One quiet line at the end of the project's list counts what is out of
sight, such as `Earlier · 8`, with a chevron like every other fold: the
rows folded away, the past sessions among them, and the
[sessions not listed](#past-sessions) as well. Every project has its line,
on screen or not, and Chord remembers across restarts which are open. Its chevron stands under the
rows' dots and its words where their names start. Opened, the line stays where
it is with the rows it holds under it, then a row such as `1 more from
before…` that opens the sessions not listed, and closes them away again. With nothing folded away, the line
opens the sessions not listed itself. While the pointer or the keyboard's
cursor is in the list, no row comes out of Earlier. A session behind it that
asks or has an unread answer says so on its row, or while the line is closed
on the line, with the ring or accent dot and the count a collapsed project
has. Its row comes out once both have left. A quiet row that starts working
brings no other row out in its place. Every row's name starts at the same
place, past its dot. No row says which harness it runs.

A row says what its agent is doing. Codex's turn-start, completion and
interruption events are read from its session log every half second. A new
session waits until a turn starts, and a resumed session follows only new
events. Terminal redraws do not start work, and a quiet terminal does not
end an active turn. This works with hooks off. An unavailable or unrecognised
log leaves the row running without the working animation.

For Claude Code without hooks, activity is read off the pty. An agent at work
streams for seconds on end and an agent waiting shows a still screen, give
or take a redraw, so more than a redraw's worth of bytes in each of three
seconds running is **working**, with the dot breathing, and two seconds
without another such second is waiting. A single burst, a clock ticking
over in the footer or a cursor blinking, is not work and holds nothing
back, and nothing the agent draws while starting counts
until it has been sent a line or a minute has passed. A session started
with a prompt has been sent one, and so has one that another session
types a line into. An idle agent also keeps house by itself: Claude Code
writes a recap of the conversation while you are away and compacts a long
one before its cache expires, each under a spinner for seconds. Once you
have read a session at rest, output nobody sent it a line for counts as
work only when it draws the bullet Claude Code puts before what it says or
does in a turn, which a recap and a compaction do not draw of their own.
That holds once the session's own turns have been seen to draw the
bullet; until then all such output can be work. Output cannot tell
everything apart: a recap or compaction that moves the conversation on a
full screen draws the bullets already there again and counts as work,
and a turn with less than three seconds of output is not seen at all.
With hooks on, every turn is reported, one the agent starts by itself
included, and output decides neither. The dot says
it on the row, with the words on hover and for a screen reader; the status
bar spells the state out.

In a conversation, an agent that needs your answer, approval or action
to go on can leave a question at the end of its turn with [`needs_user`](../hooks.md).
The row shows the question with a ring and counts once under **Needs you**.
Opening it marks it read. The ring, line and count stay through background
work, a remote machine's idle shutdown and a restart. Another question
can replace the line. Each device alerts you at most once until you write
again. A question first asked with the window in front can alert you when
the agent asks again with the window behind.

Your message or command, including a queued reply the agent takes, settles
the question on all devices. Stopping or closing the session settles it too.
An answer on a card clears only what the agent asked earlier in that same
turn. An earlier turn's question stays. There are no choices to pick for
a question left at turn end.

A team approval takes precedence. A session another agent started asks
its starter instead. A session you started leaves no question for you
when the turn came entirely from another session. A turn you took part
in can ask you, whoever else sent a message.

A session that goes quiet, ends on its own, crashes or
rings for attention while nobody is looking at it is **unread**: the accent dot, the
name a step stronger than a live session's that has been read, as it is
while a session asks for a permission, and a count on the app's icon. While
the sessions pane is out of sight, the status bar says the same count at its
end, as `2 waiting for you`. Having it on
screen in a focused window reads it. A session read stays read until the
agent does something new: a turn that ends, a permission it asks for, a
line it leaves, its own ending, or a bell while it works. Stopping a session
yourself from any device leaves its unread mark unchanged on every device
and sends no notification. An unanswered question in an integrated session
comes back when you resume it. A notice that only
says again that it waits changes nothing: Claude Code's idle notice, which
it sends a minute after a turn ends and again a minute after each recap or
compaction, and a bell or terminal notification from a session read at
rest with nothing new from it since, when its hooks report its turns.
Without hooks such a bell is news, since a short turn may show nothing
else. A session that goes unread while the
window is in the background also says so through the system, once each time
it goes unread: a notification with the project, the session and what it
waits on, the line the agent left when there is one, and a chime if that is
turned on. A question that waits on the user says so the same way, once for
each question, when it comes while the window is in the background: an
in-Chord session's permission or question, one asked by a session another
started included, Chord's question when a session wants to start
another, and an agent's change to the settings. The notification names the
project and the session that asks, and says what for in a line, with no
more than the row would show of what is asked: a question's own words, a
command by its program alone, an address without its query or fragment, a
session another wants to start by the name it would have, and a change to
the settings by what kind of setting it touches, without the agent's
reason. A notification can be read on a locked screen and stays in the
system's list, and a command's arguments and an address's query are where
a secret would be. One asked
while the window has focus is not told of later, and one answered without
the user, by a standing answer or the agent's own rules, never waits. The
window counts as in front while its page or one of its browser tabs has the
keyboard. A
click on a notification brings the window forward at what it was about:
the session, or the dock where a question is answered, which for a session
another started is its starter's. A session's notification is taken away
once the session is looked at, and a question's once it is answered or
gone. Where the system does not tell the app of a click or let it take a
notification away, the notification is left as the system leaves it; see
[platforms](../platforms.md). Both are switched
in the [settings](settings.md#notifications). A session an orchestrator
started goes unread only when it needs a permission, which no agent can
grant for it: its stopping, ending, ringing or leaving a line is the
orchestrator's to hear, and marks nothing for you. Attention comes through the pty for
every harness, as the bell or a terminal notification, which Antigravity CLI
sends as the messages its `notifications` setting turns on, with nothing
installed.
With hooks on, a row also carries a line under its name from the turn
that just ended: the first line of what the agent last said, as plain
words, so the row says how the turn ended for someone who was elsewhere.
The agent can leave a line of its own instead, why it stopped or what it
needs, which the ending keeps. Either goes when the session is looked at,
and the next prompt clears it.

The user can mark a session unread from its row's menu, to come back to
it. The row is then drawn as one that went unread by itself: the accent
dot, the stronger name, and under the name the line it last showed, the
agent's own line or the first line of what it last said, for as long as
no new turn has begun since. It counts wherever unread sessions count,
the status bar, the app's icon, the shortcut to the next session that needs
you and keeping its project active, and nothing is said through the
system, since the user did it.

A mark stays while the user stays in the session, whatever the window's
focus does, and while the user is in another session. It ends when the
user comes back to the session after another session, or a project with
none, has been on screen; when the user writes to the session, typing a
prompt into its terminal or sending a message in its conversation; and
with Mark as read in the same menu, which reads it without opening it;
and when the session is read on another device of the account that
follows it, such as another desktop, unless it had a turn after
the last one that device saw, or, for a session of a project on another
machine, when it is read in that machine's window, as [the sessions a
machine holds](../remote.md#the-sessions-a-machine-holds) says. A
message a session sends to a session it started does not end the user's
mark, and nor does anything the agent does. The first news after a mark
is said as it would be without one, and with its own line: the line the
mark put back gives way to whatever line comes with the news, on the row
and in the notification.

Any row can be marked, a session another session started and a row left
from the last quit among them. A past session, listed under its project
or behind the fold, has no menu and cannot be marked: nothing of it is
open to wait for the user, and opening it starts it again. A mark comes
back after a restart, as [after a restart](#after-a-restart) describes.

With the project's hooks on (Live updates, in the settings) the transitions
are reported by the harness. The harnesses' hooks append to a log the core
tails (Antigravity CLI's permission requests fire none and are read from
its terminal's own messages), and from the first line a session's row follows the
hooks: working from the prompt, needs permission while the agent asks,
with a hollow ring on the dot, waiting for you from the stop. A stop that
leaves the agent's own subagents running in the background is not one: the
agent has ended its turn to wait for their report, which starts the next,
and the row stays working through it, with the agent's parting line under
the name. A stop that leaves other work of its own running in the
background, a command or a call of its tools, is one, and the row keeps
their descriptions: when one finishes, the agent takes it up in a turn of
its own, though a dev server may never finish. Claude Code reports a turn that an error
from the model's service ended, a usage limit or a connection lost
mid-response, with a hook of its own in place of the stop: the row is
waiting from it, keeps the error's first line as its line where the agent
left none, and knows when a usage limit lifts where the line says. The pty
heuristic stands down for that session, except for two things the hooks
cannot say: output after a permission prompt means it was granted and the
agent went on, and, for Claude Code, after Escape or Ctrl+C at the keyboard
while the hooks say working, a screen that goes still, give or take a
redraw, for five seconds means the turn was stopped, which fires no hook,
and the row says it was cut short. Ctrl+C with words typed on the line only
empties the line, and stops nothing. At Claude Code's permission prompt,
Escape is its No, which stops the turn the same way; a digit or Enter may
be a yes or a no, and the turn is taken as stopped only when the screen,
once still, shows Claude Code's interrupted line under the turn's last
bullet. Without such a key a still screen ends
nothing: an agent running a long command, or thinking, draws only its
spinner's clock for minutes on end. An idle notice from the agent, which
it sends only once nothing of its own is running, ends the working either
way, and is news only when it does; it is what ends a turn that stopped
with no hook at all. A transition heard before the row knows its session's id waits
half a minute for it; one older than that is from a session run elsewhere,
which a resume of it here does not take for news. A turn Codex reports as
aborted, which is what an Escape does there, is a stop that says the user
cut it short. Neither turn cut short wakes a session that started others;
see [orchestrator](../orchestrator.md#when-it-is-idle).

## Subagents on the rail

An in-Chord Claude Code or Codex session's subagents hang under its row
while they run, one line each and a little smaller than a session's, on a rail from
the session's dot: a dot for its state, the agent's glyph, what it was
asked to do, its kind while it runs (Explore, Plan, general) or else
`asking` in the accent, `done`, `stopped` or `failed`, and how long since
that last changed. A session that started others has its own subagents
right under its row and the sessions it started after them; the subagents
of a session it started hang one step further in, under that session's
row. With nothing else to say, the session's second line counts them, as in
`2 subagents running, 1 asking`.

What a subagent was asked and its kind are the agent's own words: each is
cut to what a row holds, and drawn with every character that would change
how it reads without being seen shown as a marker. A subagent is a run
inside its session, not a session of its own: its row has no × and cannot
be typed into, and the rows come in the order the subagents started.

The rows are worked out from the conversation alone. A subagent shows from
the call that starts it until it is done; one started in the background is
followed past the turn that started it until its own run ends. A window
that comes to the session late, after a reload, is told by the core which
subagents are still at work, which no transcript holds, and finds their
calls in what the conversation said before. Once done
it stays, greyed, while the session is still at work and no turn has ended
since, so the subagents of a piece of work go together once the turn that
waits on them is over, or the session stops working. A subagent that asks
for a permission, or whose start the agent asks for, says `asking`, and its
request docks in its session and in the dock of the session that started
that one, as described under the dock below.

A click on a row, or Enter on it from the keyboard, opens the session at
the call that started the subagent: the folds around it and the call itself
open, the call comes into the middle of the view and is ringed in the
accent for a moment, and the keyboard goes to the composer. The thread
stops following its foot there, so what the run goes on to do leaves the
call in view. The call's step says `asking` while its subagent asks. The rows are on the pane's cursor
walk, and Left on one climbs to its session. They are no stops for Tab of
their own, as no row in the pane is.

Rows coming and going never move what is under the pointer or where the
keyboard is walking: while either is in the pane, the subagent rows of the
sessions above it keep what they show, a row that has gone standing as
done and one that has come waiting, until both have moved off or away;
the rows below come and go as they will, and the session's line counts the
rows it shows. A screen reader is told politely as subagents start: a
session's starts within a moment and a half are said in one line, with
what it was asked for one alone and a count for several, each subagent
once. One whose call was made before the window came, such as one read
from what the conversation said before, is not news and is not said.

Folded to the narrow column, the subagent rows keep their height so nothing
moves when the pane opens, and show only a small dot for each, packed
beside the session's rail, which runs straight past them to the sessions it
started. With no words beside them the dots differ in shape: running is
filled, asking a ring with a halo, done a plain hollow ring, failed a
cross.

A session in a terminal shows no subagent rows. Its hooks could say when a
subagent starts and stops, but not what it was asked or which call started
it without hooks on the agent's own tool besides, so the window does not
guess.

### Codex's subagents

Codex runs each of its subagents as a conversation of its own. A row's
kind is the role Codex gave it, such as `explorer`, where the call did not
name one, and the nickname Codex gave it is in the tooltip of its thread's
title. Codex's other calls on its subagents are steps that say what they
do: waiting on them, writing to them, giving them a follow-up task,
interrupting, stopping or resuming them, or listing them. A call that
writes to a finished subagent, gives it a follow-up or resumes it sets it
working again, and each such run of work is a row under the call that set
it working. Codex's rows leave when the turn ends, since a subagent works
for the turn that started or woke it; one still at work then ends with no
word of how.

A subagent's request docks in the session, as a Claude Code subagent's
does, and is withdrawn when the subagent ends. Only a subagent working for
the turn that runs may ask; a request from any other is declined.

A click on a Codex row, Enter on it, or Open on the call's step opens the
subagent's conversation in the agent pane over the session's, read only:
what it was asked, then its work and its answer. It takes no message, as
Codex directs its subagents and you write to the session that started
them. A line in the composer's place, and Back to the session in the
header, lead back, and so does Esc from anywhere in the pane but a field
or an overlay that holds the keyboard. The session's own conversation
stays out of reach while one is open, and the conversation closes when
another session or project comes on screen. It is read when it opens and
again every 4 seconds while the subagent runs, and once more as it stops,
one read at a time: a read that falls due while another is out is
dropped. Each read starts a Codex app-server, as reading any Codex history
does, so a subagent left running costs one every 4 seconds while its
conversation is open.

A subagent's thread is not listed among a project's past sessions.

## Accounts

With accounts named in the [settings](settings.md#accounts), a project
runs under one of them, and its header carries the account's name as a tag
when that is not the harnesses' own. A new session's line in the palette
then names the account it starts under, and Change asks for the account
first, under `Under which account`, before the harness. A project that
names an account of its own in the settings starts every new session under
it. A project that names none starts one under the account last picked
for a new session there, marked `last picked`, and until one is picked,
under the account for every project, marked `this project's`. A pick is
kept for the project only, and between runs. A session another session starts runs under
the account the start names, else under the starter's when that was
chosen for the starter, else under its project's, as the
[orchestrator](../orchestrator.md#the-tools) describes; its row under the
starter names the account when it is not its project's. A resumed session uses the resolved login folder it started on, including after its account changes or is removed. When the session moves here, the login where it arrives replaces the saved login for both the conversation and the session. A missing folder that was recorded as existing stops resume. Where saved accounts exist, the status bar names the login, Default included, and shows its allowance. Without saved accounts it keeps the harness’s usual readout. Equal resolved folders for the same harness on the same machine share one set of figures, even when several accounts use them. The details name those accounts and the folder. An unreferenced retained login is labelled by its folder. Different folders may still share a provider allowance, which Chord cannot detect reliably.

Past sessions are read once per distinct login folder and listed under their project without saving a login for each listed conversation. Listing keeps the source login in memory. Taking up a conversation saves it. With saved accounts, a past row names its login only when it is not Default. Project headers keep the bundle name; their tooltip lists its harness logins. With saved accounts, a new session’s line names its account, harness and login. Aliases of the same login are marked same login. Profile inheritance and cross-login approvals compare the resolved harness login, keeping the other approval rules.

## Codex profiles

A Codex profile is a configuration of its own for Codex, a file named
`<name>.config.toml` in the account's Codex home whose settings Codex
takes over those of its `config.toml`. Where the account a new Codex
session starts under has profiles on the project's machine, the session's
line in the palette names the profile it starts under, and Change asks
which, under `With which Codex profile`, after the account and the
harness.
No profile comes first, with the model and the effort the session would
start on without one, where those are known. Each profile follows by name,
with its file's name and the model, the effort and the provider the file
sets, and how many of its settings are left out, such as `2 settings left
out`. A new session, New session in Chord and in a terminal included,
starts under the profile last picked in the project, marked `last used
here`, while the account still has it, and otherwise under none. The pick, no profile included, is kept for the project only,
and between runs. A session that follows a workflow is not asked and runs
under none.

A session under a profile starts on the model and the effort its file
sets, Codex's own where it sets none, and takes only the permission mode
from what is kept, as [what a new session starts
on](../integrated.md#what-a-new-session-starts-on) describes. Its row
shows the profile's name after the model. The status bar names it after
the account, as `profile:` and the name, and its tooltip names the
settings left out. The composer's model menu is
headed with the profile's name and marks the model its file sets; a model
picked there holds for that session alone. What a profile's file may set,
and what is left out of it, is in [Codex
profiles](../adapters.md#codex-profiles).

A session another session starts runs under its starter's profile when
both run Codex under the same account on the same machine, and under none
otherwise; a start cannot name one. A session that comes back after a
restart runs under the profile it ran under, and one resumed from the past
sessions under none.

When the selected profile is missing from the account, choose
**Resume without the profile** to continue without it.

## Names

A project is its folder's name. Two open projects with the same name each
take as much of the path above them as tells them apart, so two checkouts
of `main-truck` read `work/main-truck` and `spike/main-truck`, the part in
front of the name dimmed.

A row reads `New session`, in a quieter ink than a name, until something
names it: the harness's title, a name the user gave it, the name the agent
gave a session drawn as a conversation, or the first words of the first
message the user sent it. Claude Code writes the
session's name into the terminal title, with a status glyph in front and its
own name around it; both are stripped, and a title that was only ever the
harness's name is no title. Codex keeps names in its own index, which is
polled. A name is kept by session id, so the past-session list shows the
name you knew a session by, and resuming it starts the row under that name.

A conversation that [goes on from its notes](#going-on-from-the-notes) is
a new one with an id of its own, and the row's name is kept under that id
as well, the user's own name staying the user's. A row that comes back
under such an id with no name kept for it takes the name of the nearest
conversation it went on from. Where none of them has one, it takes the
title the first of them is listed under, since a conversation that went
on begins with its briefing and its own title is no name. A row nothing
names reads `New session`, never its id or a number, and so does a session
in a terminal whose first message the window never saw. A past session
with no title reads `New session` too. Everywhere else the window names a
session, in a tooltip, a notification, a question before a close or a
start, a shell's owner, it uses the words the row reads; a question before
a close adds the project where a row in another project reads the same.

A name the user gives a session through the harness's own rename command is
the row's name at once and from then on. An in-Chord session hears it
from the harness; for a Claude Code terminal session the transcript records
it, and the end of the transcript is read as the session's working folder
is, every couple of seconds while it is on screen. A title the harness sets
later does not replace it, and a later rename does.

A slash command is never a name. A row named from its first message passes
over a message that is a command, a slash and a word with nothing or a
space after it, and takes the first message that is not one; until then
it keeps its plain name. A past session's title passes over commands and
what they printed the same way. Nor is a line that is only web addresses or
paths: the first words are the message's first line with words, and the
address or path only when no line has any. An address in angle brackets, a
Markdown link or image alone on the line, one starting `www.`, several
addresses on one line, and a path in quotes or with spaces, plain or
escaped as Finder pastes it, all count as only a place; a line with any
other word does not.

Claude Code and Codex do not title a session drawn as a conversation by
themselves, so the agent names it. It is told, in a conversation only, to call Chord's
`name` tool once per conversation, in its first turn: alongside the first
other call it makes, or on its own before it answers when that turn makes
no other call. Only the conversation's own agent calls it, never a
subagent. Claude Code has the tool at hand from the start rather than
behind its tool search. The name is a few words like a commit subject. The
tool joins the words onto one line, takes off quotes, backticks or
asterisks that wrap the whole name and a trailing full stop, and refuses a
name with no letters or digits or longer than 60 characters, or a call
from a session that is not a conversation. Its reply says Chord
names the row with it unless the row already has a name. The row takes the
name in place of the first words of the first message, which stand only
until it arrives, and takes it once: a later call changes nothing. A name
the user gave, the name a start gave a session another started, a name
kept from before and a title the harness set all stay, and a name that
reads as another live session's, the user's, Chord's or an agent's
is not taken, the first words staying. The first words stay the agent's to
replace across a restart and across closing the conversation and resuming
it, until the agent's name arrives. A conversation of any harness that has
Chord's tools makes the call, and a title Antigravity CLI gives its own
conversation stays like any other the harness set; a session in a terminal is
not told to and is named as before.

## Following the session

The changes pane follows the session, not just the project. Every couple of
seconds the core is asked where the active session's process is working, and
a directory it has not seen before is resolved to its repository root. When
that is not the project's own worktree, the pane watches it instead and says
so in its header: the agent has moved into a worktree, and the changes there
are the ones to review. Switching to another session switches back. This
relies on the agent changing its process directory when it enters a
worktree.

## Sessions in Chord

How a harness's sessions run is a setting per harness, in Chord to begin with
on a new install; see [settings](settings.md#sessions). Switching it moves the
sessions already open, as [when the setting is
switched](#when-the-setting-is-switched) describes. A harness runs
in Chord only where the core says it can drive it in messages, and the
rest run in a terminal. A session under a
[workflow](../orchestrator.md#following-a-workflow) runs the way the setting
of its orchestrator's harness says, as any session does, and is told the
workflow either way; so does a resumed one. The line a
new session starts from says which way it runs, and Change on it, with the way
in use under the cursor, starts it the other way. The way picked is the
project's for that harness from then on, until the harness's setting is
switched. The palette also has a command, beside New session in the project on
screen, that starts one at once the other way than the line would, for the
harness the project used last. Started either way, a session is a pick, as a
harness picked is, and runs alone whatever the project follows. The + and
New session start the way the line says, or with agents and teams off the project's workflow, so
nothing is asked of someone who never changes it. An in-Chord session is
driven through the core in messages, as [sessions in Chord](../integrated.md)
describes, and is a row like any other: it is listed, stopped from its menu,
brought back after a restart and resumed the same way.

### Session row menu

Right-click a session row or focus it and press Shift+F10 or the menu
key. Use the arrows to move, Enter to select and Esc to dismiss.

- Choose **Mark as unread** or **Mark as read** to change the
  [row indicator](#what-a-row-says).
- For a running session, [Stop session](#closing-a-session) ends its run.
- For a harness that supports both interfaces, use **Reopen as a
  conversation** or **Reopen in a terminal** to switch in the same row.
- Other actions depend on the session. See [forks](#forking-a-conversation),
  [notes](#notes), [secrets](#secrets) and [moves](#sessions-on-other-machines).

Reopening stops the
session and, once its process has ended, resumes the same conversation the
other way in the same row, with its name, its token, its place, its shells
and the sessions it started, so the tools of the session and those of a
session that started it go on naming it. The prompt a started session
began with is not given again. A conversation nothing was said in has
nothing for its harness to resume, and starts afresh the other way, in the
mode kept for it. The row stays live throughout: nothing
watching it, a wait of the session that started it among them, hears that
it ended, and such a wait counts it as at work until its next run is up.
A line another session sends it meanwhile goes to the next run. While a
terminal session's harness is quit, the pane shows `Reopening as a
conversation…` where its terminal was. In the middle of a turn, where
the run would end a command it left running in the background or what was
allowed for its session alone, or where a conversation went back to a point
a terminal does not take, the pane asks first, saying what reopening ends
or brings back, at the top of the pane above the field that opens go to, where it
asks before closing busy shells. For a conversation that went back, it
also offers Write a message first, which puts the question away and the
keyboard in the composer: a message sent from there lets the point go,
leaving what was gone back on behind, and a terminal then has nothing of
it to bring back. Any other
start in a terminal of a conversation held where it went back, such as a
past session resumed that way, does not start: the pane says why and
offers Open as a conversation, which goes on from the point. A row left
from the last quit only changes the way it will start.

A terminal Claude Code session is quit as the user would quit it, with
Ctrl+C a press at a time. Claude Code writes down the mode it resumed a
conversation in as it starts, and the mode it ran in only as it shuts
down, on a quit or a hang-up, and a kill on Windows would leave it no time
to. One the presses do not end is hung up on, and any other harness's
terminal session is hung up on at once. A run that has not ended within
twenty seconds is left as it was, and the pane says the session was not
reopened. A mode chosen on the chip while the session is being reopened
is the one it goes on in.

The session starts in the mode the harness resumes it in that way, as for
any resume, except that a conversation whose last run was in Chord goes
on in a terminal in the mode it ran in there, which the harness's own record
does not hold, so a terminal never starts looser than the mode last chosen
on the chip. Bypassing permissions, or a mode a session cannot switch to,
is never passed on; the harness's settings decide then.

The agent pane's header names the session; a terminal session's header names the model it runs on as well, where a conversation says it on its composer. The
status bar names the branch the folder has checked out; what the session is
doing, working, idle, asking the user or waiting for a permission, is said
by its row and carried by the bar for a screen reader, as
[the status bar](layout.md#the-status-bar) describes. The bar, the row's
dot and the row's words decide it the same way, from the session's own events: a
turn that only waits on the sessions it started is working, and a session
at rest while sessions it started work reads `a session working` or `2
sessions working`, with its dot breathing. At rest, a session reads `idle`
where the app knows its turn ended, an in-Chord one or a terminal one
whose hooks report its turns, and `running` where its activity is
guessed. A session another session
started is named by the name its start gave, cut to 60 characters, or by
the first line of its prompt; a name that reads as You or Chord, in any
case or with anything unseen around it, is never taken, since the thread
says You for the user alone and Chord for Chord's own
messages, and nor is a harness's own name, Claude, Claude Code, Codex, Antigravity or
Antigravity CLI,
whatever marks stand between its words, since the dock names an agent's
own requests by it, nor a name another live session has, ignoring case,
spaces, accents, anything unseen and letters of other scripts that look
like Latin ones, or a name whose letters mix scripts, so no message, row
or request can pass for another session's, Chord's or an agent's; the start
tool says which it was to its caller, and the session is named by its
prompt instead. A name the start gave is kept by the session's id, so the
session is called so after a restart too. Under it is the thread. The
thread and the composer span the pane, as the terminal they replace does,
with a margin that grows a little with the pane and narrows in a narrow
one. Code, diffs, what a command printed and tables use the whole width;
words wrap at about 140 characters, so a line still reads in a wide pane.
The user's words sit to the right in a
tinted bubble under You, and nothing else does. The images sent with a message
stand above its words as small thumbnails. Each is a button in the thread's
own walk, named "Open image 2 of 3" and opened with a click, <kbd>Enter</kbd>
or <kbd>Space</kbd>, which shows it at full size in the viewer without moving
the thread; each opens on its own, and the viewer has no step from one to the
next. An image whose data is gone is said to be no longer available and is not
a button. What another session sent,
the prompt it started the session with or a message it sent later, stands
on the left with everything not the user's, as a notice rather than a
message: no bubble, lined up with the agent's text, in the quieter ink of
the thread's own notes, under From and that session's name, its time and a
way to go to it. What Chord sends of its own, to wake a session
that started others, stands the same way under Chord, with nothing to
go to and nothing to put back in the composer; see
[orchestrator](../orchestrator.md#when-it-is-idle). Each session in it is
named as the user knows it: by its row's name, and once its row has gone,
as it does when the starter stops it, by the name it was started with or
known by, and as a session where none is kept. Its id is for the agent
alone. A message is known as
another session's by the id it was sent under, never by its words, so the
user's own message reads as theirs whatever another session sent; the sentence Chord adds to a started session's prompt, asking it to end with a report, is
never shown as part of it, only behind a fold of its own. The agent's run
on the left under the model it ran on, or the harness's own name where that is
not known, with the time, down a quiet line at the side. Codex's app-server
names no model for a turn, so every run of a Codex session, live or read
back, goes under the harness's name and keeps it over a reload; the model it
runs on is on the composer's model chip. What the session
shows is chosen by the kind of each call and the shape of what it carries,
the same for every harness. What the agent wrote is drawn as
Markdown, its code and tables included, and grows in place while it streams,
with a caret where the next words come. An image the agent names by an
address in Markdown is shown as a link to it rather than fetched. The thread stays at
its foot while new content comes, and where the user scrolled to otherwise,
with a button back down; only the user's own scrolling stops it following,
and sending a message takes it to its foot.

HTML in what the agent wrote, its thinking, its plans and a subagent's words
included, draws the same elements as in a [presented
document](../hooks.md#the-agents-tools): a paragraph, block or heading
aligned, a link, a line break, a rule, details that fold open, keys, subscript
and superscript, bold, italics, code, an image and a picture. A key is drawn
as a key cap, and an image keeps its shape. An image or a picture's source is
drawn only when the image is written into its address, as a `data:` image, so
nothing is fetched and no file of the project is read; any other shows as the
text of its tag. A tag that is not one of these, or that carries anything more
than they need, shows as the text it is, so a script, a style, a frame, a form
or an event handler never runs, and HTML cannot make a code block's Copy or a
command's Run. A comment is left out, as a browser leaves it out, so a marker
an agent writes for itself, such as the one Antigravity CLI ends a finished
goal with, does not show; while the words stream in, a comment not yet closed
is held back. A comment in a presented document shows as its letters. A link, in HTML or Markdown, is drawn only to an `http` or
`https` address and says where it goes; any other Markdown link, an email
address or a place in the text among them, shows as its words, and in HTML as
the text of its tag. A `div`, a fold or preformatted text the agent opened
with a block of HTML holds the blocks after it up to its closing tag or the
end of the message, while a paragraph, a heading and every other element
closes at the end of its own block; a closing tag inside a list or a quote
does not close one opened outside it. In a plan every fold is drawn open, its
summary a plain line, and none can be shut. Elsewhere a fold's summary is part
of the thread's arrow walk and opens with a click, <kbd>Enter</kbd> or
<kbd>Space</kbd>. While a reply streams, a tag that has only half arrived at
its end is held back until it is whole, outside code; a blank line, or a new
line that starts none of its attributes, ends the wait.

The user's own message is drawn with the little Markdown a message uses: a
quote of lines that start with `>`, lists of lines that start with `*`, `-`
or a number and a dot, code in backticks and fenced code, bold, italic and
links to the web. Whatever is not plainly meant as one of these shows as
typed. Bold and italic are made only with `*`, and only where the opening
`*` stands at the start of a line or after a space, before a word, and the
closing one stands after a word, before a space, the end, or a mark other
than `/`. So `src/*.ts and lib/*.js` and `__init__.py` read as typed. A
backslash, a character reference such as `&copy;`, an indented line,
headings, rules, tables, struck text and HTML show as typed too.

A quote or a list ends at the first line that does not start as one, so the
words typed under a quote stand under it. Every line break and every blank
line typed is kept. Each list item shows the marker it was typed with, its
number as typed or a bullet, and items typed on adjacent lines make one
list whatever their markers.

A link is drawn only when it points to an `http` or `https` address, and it
opens in the browser. Any other link, an email address among them, shows as
typed. A link's title holds the address it goes to, after the title its
Markdown gave it, and a link whose words name another address shows the
real one after it in brackets. A reply's links carry the address in the
same two ways. An image is never fetched: one with a web address shows as a
link to it, and any other as typed. A mention inside a link is its plain
`@` word.

A fenced block wraps or keeps its lines and scrolls sideways by the same
rule as one in a reply, described below. A message with none of
this reads exactly as typed. Anything unseen in a message, inside code and
in a link's address too, shows as its marker. A message waiting to be sent,
one read back after a rewind or a restart, draws the same way; a command
run with `!`, what another session sent and what Chord sends of its
own show as typed.

A conversation of any length opens and scrolls as a short one does. The
thread draws only the messages and runs in and near the view, a screen's
worth either side, and keeps the space of the rest at the height each was
last drawn at, or at what the first ones drawn averaged, so the scrollbar
spans the whole conversation. What the reader looks at stays where it is
when what is drawn above it turns out taller or shorter than reckoned, or
when earlier messages come above it; while the user scrolls, the space
above takes up the difference rather than the view being moved. A fold
stays open while it is out of view. A selection keeps what it lies in
drawn while the view is no more than a long stretch away. While a reply
streams, the blocks before its last are drawn once and kept, and only the
last is drawn again as words come, so a long reply streams as a short one
does and a selection in what it has already said holds. While an element of
its HTML is open across blocks, everything it holds counts as the last.

<a id="mcp-apps"></a>

**MCP Apps.** In a live Claude Code, Antigravity CLI or Codex conversation,
an app appears just below the folded work that produced it. Chord's
`present_app` starts the view automatically when Chord can verify its
server. Antigravity CLI calls that give only a combined tool name or
could use a project's own server wait for Open. Chord labels its own
views with the page title or “App”. Other views show the page title or
tool name followed by the server name and wait for you to choose Open. Open only views you trust.
The tool step keeps the original text.

A view starts automatically only once its conversation is on screen.
Up to three views can run in a window. A fourth waits for Open, which
closes the oldest running view. Scrolling past a view keeps its state.
Close stops it and leaves an Open button. Tall views scroll inside the
conversation.

When a view fails, expires or takes more than 15 seconds to start, its
line shows that it is unavailable and gives the start of the text result.
After a reload or restart a past app stays stopped. Its line says it
is no longer running. The same happens when a remote machine reconnects
and Chord has to read the conversation again because the machine cannot
replay missed events.

Failed or denied presentations have only the step. Subagent calls have
text alone. The [phone](phone.md#reading-parts-of-a-conversation) shows
a text line.

All three harnesses can show a self-contained view returned with a tool
result or supplied through Chord's `present_app` tool. These views support
local interaction only. A reads-only session may offer a local `present_app`
view because it has no tools and changes nothing. The ordinary approval
policy still applies. A resource URI alone needs Codex 0.178.0 or later.
Claude Code and Antigravity CLI give Chord no way to read a URI through
the tool's existing connection. See [what each harness supplies](../integrated.md#mcp-apps).

Views offer no follow-up tools while the session reads only, is in Plan,
or is in a team run. The core checks these restrictions again when a call
is sent, including after the question opens. A refused call says why in
the conversation.

When a view fetched through Codex asks to run another tool, Chord shows
the server, tool and arguments outside the view. Allow once sends that call to the same server
and gives the view its answer. Deny refuses it. Closing the view discards
its state. A call already sent can still take effect.

Views must work inline with the scripts and styles they carry. They run
in two sandboxed frames. Chord asks the browser to disable DNS prefetching
and block WebRTC. Browsers can ignore these directives, so network hints
may still reach a host. Chord also removes the WebRTC connection and
transport constructors before app scripts run.

Chord removes embedded documents from the page and from shadow roots
created with `attachShadow`. In Chromium and WebKit, an iframe inside a
declarative shadow root (`<template shadowrootmode="…">`) can still run
scripts without a click. Chord applies the same
[WebRTC and network restrictions](../hooks.md) to that frame as to
other frames in a presented page.

Apps can use inline scripts and add script elements at runtime. Event
attributes such as `onclick` work in the supplied HTML and in markup
added with `innerHTML`. Use `parent.postMessage` for the handshake and
protocol messages. Calling `parent.focus()` does nothing. Click, tap or
Tab into the view to type there.

Chord grants no file access, external links, forms, storage, popups or
access to the conversation. A view cannot ask Chord
to send a message or switch to full screen.

What the agent did between two things it said folds into one line, such as
Worked for 3m, changed 3 files, ran 1 command, which opens into the steps:
each tool call with what it did to what, its input, a command's output as it
came, the files it changed as diffs, and a subagent's own run under the call
that started it. When the work changed one file, "changed 1 file" opens
[that file](#files-an-answer-names) and the rest of the line the steps. The
changes pane stays the place to review changes. While a
turn runs, a line at its foot says what the agent is doing now: running a
command, reading a file, thinking, waiting for an answer. The time a stretch
of work counts stands still while the agent waits for your answer, and leaves
the wait out afterwards. A window that opens or reloads after the answer does
not know of the wait and counts it. Chord's own
tools are worded for a person, by the session's name in the sessions list
where a call names one, between quotes: starting a session, writing to it,
reading what it did, and the same in the past tense once the call is done,
a start then with the mode the session begins in, as its answer says.
A session whose row has gone keeps the name its caller gave it. An agent's
request to use one of them reads the same way in the dock, as what it would
do: asks to start a session, to write to one. Another server's tool reads as
using that server's tool, by the server's own name; a connector the Claude
apps add to an account is named without the prefix they give it, which the
core leaves out before the window sees the call; the whole request still
gives the name as the agent made it. Some of Chord's tools are not
drawn at all: wait, which an agent calls to hear from the sessions it
started, notify, which leaves a line on its row, needs_user, which leaves
a question at turn end in a conversation, name, which names the
row, and note and notes. None has a step, a
count in the line work folds into, or a line at the foot of its own, and
none folds anything: what the agent wrote before them stays the last
thing in its run, in full, and a wait that follows a wake leaves it so as
well. Thinking that one of Chord's own calls comes right after,
with nothing between them but more of those calls and empty thinking, is
not folded into work, whatever the run does next: it is drawn in sight
under a label that calls it a summary of the agent's thinking, as an agent
often puts its answer there, or where it stands before a wait, and keeps
only a closing line, or nothing, for its words.

Claude Code sometimes records a line for you as thinking. When a
thinking block with text immediately follows an empty thinking block in
the same message, Chord shows the text as the agent's words where it
appears. Work before and after the line folds separately. Opus 5.5 and
5.6 can also omit the empty block. Chord shows an unpaired line from
those models when it is the first thing the agent says or does after
taking a message from you mid-turn. The desktop and phone use these
rules both live and when reading a saved conversation.

Other thinking stays folded while the run continues. A run ends when
the turn ends or the agent takes another message from you. When a run
ends on work, Chord shows the last thought before that work below its
folded line if the agent said nothing after the thought.
The session's row takes its line by the same rule. While a turn is only waiting, its foot says on what, in the
wait's own words: waiting on a session by its name, or on the sessions it
started. A plan is drawn
where it came and changed in place, a question the user answered with the
answer, a secret one without it, and a compaction, a notice or an error
where it happened. The sessions an agent started with Chord's start
tool show under its run as rows, each with its state, name and model and a
way to open it.

The error under a failed turn keeps its line breaks. When the error
repeats the agent's last message, the thread says only that the harness
reported a failure.

Five things in the thread can be copied whole, each with a quiet Copy that
shows while the pointer is over it or the keyboard is on the Copy: the
user's message, a reply as Markdown, a code block, a command and a
command's output. A message is copied as its words, as typed rather than as
drawn, without what Chord added to it. A reply is everything the agent said in that run,
its text joined, without its work or the sessions it started. A code block,
at the top or in a list or a quote, is its code without the fences, and a
command is the command alone, from a Copy drawn over the end of its step's
row, before its status, so at rest the row is the command's. A click, Enter
or Space copies what is there at that moment, so a reply still coming is
copied as far as it has come, and the word turns to Copied for a moment,
which a screen reader is told once. Copying leaves the scroll and the
keyboard where they were, and nothing moves when a Copy appears. The text reaches the system clipboard through the app rather than
the page, the same on macOS, Linux and Windows. Selecting text and the Edit
menu's Copy work as they do anywhere else.

A fenced block that holds words, one with no language or marked text,
Markdown, message, email or comment, wraps at the block's width, at word
boundaries, and a line that starts with spaces or a list marker keeps its
continuation lines under its words. Copy still gives the lines as written.
A block with no language that is laid out in columns, such as a table or a
tree drawn in text, aligned output or a diff, keeps its lines, as does a
block in any other language, and scrolls sideways, since wrapped code
misleads.

### Finding text in a conversation

The conversation can be searched with find, which looks in all of it
whether the thread draws it yet or not: the messages, the user's own as
they read once drawn, what the agent wrote as it reads rendered rather than as
its Markdown, plans, questions and
notes, earlier messages read from the transcript, and inside folded work
each step's command, input, changed lines and output, a subagent's run,
and what the user told the agent when refusing a call. The labels around
them, who spoke, when, the line a stretch of work folds into and a step's
verb, are not looked in. Case is ignored unless the words looked for hold
a capital.

Opening Find reads any remaining pages. The bar says “Looking…” until
the search covers them. Closing Find or leaving the session stops it
from asking for more pages.

The bar opens over the top of the thread with the count, such as 2 of 7,
or No matches in the warning colour, which it does not say while earlier
messages are still being read, and buttons for the match before, the
next one and closing. The thread keeps room at its top for it, so its
first message is never under it. Every match drawn is tinted and the
current one filled; the marks are painted over the text without changing
it, so selecting, copying and links work as ever. A new search starts
from the top of the view, or from the match the words were on before
they changed. Stepping brings the current match into the middle of the
view and stops the thread following its foot, drawing its turn if it is
not drawn and opening the fold and the step that hold it; they close
again when find moves on or the bar closes, unless the user opened or
closed them meanwhile. A fold the agent wrote in HTML that holds the
match opens too, and stays open. It glides from near and is there at once from
further than a screen away, or always where the system asks for less
motion. Closing the bar leaves the thread where it is and lets go of
what find read.

While the conversation changes, a reply streaming among it, the count
stays right and the current match stays on what holds it; words that had
no match go to the first one that comes. A long conversation is counted
a slice at a time, and typing never waits on it. The keys are in
[focus](../focus-model.md#a-session-in-chord).

### Permissions and questions

A permission the agent asks for docks over the composer rather than in the
thread, drawn as every ask is: who wants what on its first line, the agent
or one of its subagents, the thing itself in a block of its own below, then
numbered choices with the yes first. It says the agent wants to run a
command only for a call known to be one; otherwise it names the tool. A command of several
lines is shown whole from the start. A path is read against the folder the
request runs in, and is taken as inside the project only when it plainly
resolves into it: one that climbs out, or a folder the request runs in that
is elsewhere, is marked outside, and one that starts at a home folder,
names a variable or a glob is marked as not plainly in the project. The
mark comes before the path, as in "a path outside the project:
~/.ssh/authorized_keys", so no path can push it out of sight.
Whenever any path of a request lies outside the project or not plainly in
it, the line itself says so and how many, and those paths are listed before
the description the agent wrote, which is cut like other long text. A link
inside the project that leads out of it cannot be seen from the window. A command, path or address
longer than the line holds is cut, with its whole a fold away that opens
in place, and the line says in the warning colour how many characters the
cut leaves out, a subagent's description included. A request the core cut
before it reached the window, as it does past what a connection should
carry, says so on its line in the warning colour, that it is longer than
Chord can show and its end is hidden; its folds say they show it as
far as it came, never whole, and a step whose input was cut says so on its
row. An address is read
after trimming, whatever its slashes, and the line names the host it really
goes to, since its start can look like another; where a client such as curl
would read another host from it, as with a backslash before an `@`, it
names that one too, and it says in the warning colour when the address
names a user before its host, holds a backslash, or has a host that mixes
scripts. The whole request, with the tool it names, is a fold away
wherever the line does not say all of it. What the request holds scrolls
between its line and its choices, which stay in sight whatever it holds.
Allow once allows the call once and remembers
nothing; Allow for this session keeps it for the session, and Don't allow
refuses it, with words for the agent if the user wants. For Claude Code,
the remembered offer names every suggested allow rule, including any rule
for a path the command reads, and sends each suggestion back separately.
Allow for this session keeps every rule for the session. Always allow
keeps rules in the project's uncommitted local settings, except for those
the harness suggested for the session, which stay for the session alone.
The offer says which rules it keeps in settings and which for the rest of
the session. Always allow and
Don't allow, and stop, which refuses it and stops the turn, wait behind
More. Each answer has one number in every request: 1 Allow once, 2 Allow for
this session, 3 Don't allow, 4 Always allow and 5 Don't allow, and stop. One
a request does not offer leaves a gap, and its number answers nothing: the
line under the choices says that it is not there and which number refuses.
A number behind More opens More and marks that answer, the line says to
press it again, and the second press takes it. The keyboard is on the card meanwhile, so only the number takes it. For half a
second after the first the choices take no answer, so a key pressed again
too soon answers nothing; a held key never answers.
Less, last in the row, hides them again. The numbers count while the
keyboard is anywhere on the card but in a field. A click on the card gives
the keyboard to the card itself, drawn with a ring around it: the numbers
count from there, and Space and Enter answer nothing until the arrows or Tab
have moved to an answer. What the pointer passed over never decides what a
key answers. The keyboard is on the card in every other case too: after a
click on an answer, after a refusal with or without words, after Esc from the
field for those words, and on a request that takes the place of one answered,
withdrawn or replaced. A question to start a session, for one more round of
review, to change a setting, to trust a folder or to open a page has the
same numbers: 1 is its yes, 3 its no and 4 a yes that stands. A
line under the choices says what the one in focus or under the pointer
does. A question docks the same way with its options, answered by
picking one where one is all it takes, with room for the user's own words
where it takes them. A click on its card gives the card the keyboard in the
same way, and where the card asks one question its options are picked by
number from there; with several, a number counts only among the options that
have the keyboard. A secret answer is typed hidden. The options' names
and their descriptions stand in a column each, the same two for every
question on the card, and in a narrow pane a description goes under its
name. A question that may
be left blank says Optional after its words, and Send is offered once every
question not so marked is answered; until then Send says which are left.
A question left blank shows as Left blank in the conversation. A lone
question that may be left blank is answered with Send rather than by its
pick, and its one pick is taken back by picking it again. A form an MCP
server asks a Codex session to fill in docks as a question with one part
per field, each saying which server asks, and the first what for: text and
numbers are typed, yes or no and a list of values are picked. A part says
what its field takes where the form sets it: a number's range, how long
text may be, how many picks, or a format such as a date or an email
address. A field's chip shows its title cut to 28 characters, and the
question reads it whole. An answer the form does not take, such as a word
where it wants a number, or text that is plainly not the date asked for,
shows why under the question, which stays open. Skip declines the form. A form
of a kind the dock cannot show is declined with a note in the conversation
that says so. An MCP server that asks a Codex session's user to open a page
docks with its words, the address whole and the host it goes to: Open page
opens it in the browser and lets the server go on, and Skip turns it down.
A message the user sends meanwhile leaves the page unopened and goes into
the turn.
A Codex MCP server that needs signing in again says so in a note with a
Sign in button, which opens the server's sign-in page in the browser; the
note then says it is signing in, and once that ends, that it is done or
why it failed, with Try again. A session on another machine has no button,
since the sign-in page would answer there: the note gives the command to
run in a terminal on that machine, such as `codex mcp login linear`, the
name quoted where a shell needs it. A question is
answered by its picks or by the user's own words, never both: typing
unpicks its options, and picking one empties the field. What the user
picked and typed for a question stays as they left it for as long as the
question waits, however often the dock is drawn again or shows another
request first. A message the user sends from the composer while the agent
waits on a question of its own is their reply to it: the question leaves
the dock, the step that asked it says the user replied in a message
instead, and the agent reads the message in the same turn. One message
settles every question of the agent's own that is open. A question a
subagent asked stays, as a permission request or a plan waiting for
approval does, and the message waits behind it until it is answered. A
slash command, or a message another session or a plugin sends, answers
no question. With Codex the message goes into the running turn when the
turn waits on nothing but the questions the message answers, and the
question closes once Codex takes the message. While the turn also waits
on a permission, or Codex will not take the message into the turn, the
question stays and the message waits for the turn to end. Antigravity
takes no message in place of an answer: its question stays and the
message waits for the turn to end. A
permission the agent withdraws before it is answered says so on the step
that asked for it, or where no step is known in a note that says what it
was for, as a question that settles itself does. When the dock goes by
itself while it has the keyboard, the keyboard goes back to the composer;
where another ask takes the place of the one answered or gone, the
keyboard goes to its card, one arrow away from its first choice. Esc in an
ask put over the window gives the keyboard back to where it was and answers
nothing. An answer to one gives the keyboard back to the pane in use, and one
that goes by itself passes it to the card of the ask that takes its place, or
back to that pane. A screen reader is told of each new ask
once, politely, by who asks and what for, whether it is docked or put
over the window.

The dock also holds the requests of the sessions this one started. One of
them names the session that asks, after the step it was started for when
it has one, as in "Work: Fix the cache wants to run" over cargo test, and a
subagent inside it by both, as in "The subagent for Check every link in Fix
the broken links"; Open beside it goes to that session, whose own dock
holds the same request, and for a subagent's request opens it at the call
that started the subagent, as its row on the rail does. A name longer
than the line holds is cut wherever the dock says it, and the line says
in the warning colour how many characters are cut. It is answered exactly as it is there, and every
choice acts on that session: the line under the choices names it, what a
choice keeps is that session's, and Don't allow, and stop stops that session's
turn. A rule kept for good goes in the local settings of the folder that
session works in, which every session there reads, so the line names the
folder and says so, as in "in demo's uncommitted local settings, for every
session in demo". The answer goes to that session's own request and to no other, it is
the user's alone, and the agent of the session on screen is neither told
of it nor given any way to answer. A request answered in one place goes
from the other at once. A started session that runs in a terminal can be
answered only in its terminal, so its ask shows with one choice, Open,
which goes to it with its terminal focused, and leaves the dock once the
session stops asking; its hooks say only that it asks, not what for.

Requests are answered one at a time: the session's own first, in the order
its agent asked, then those of the sessions it started, in the order they
asked. The dock says how many more wait, and from which session when they
are all one session's. While the pointer is over the dock or the keyboard
is in it, the request shown stays until it is answered or goes, and what
arrives meanwhile waits behind it; the dock tells again whether the
pointer is over it whenever what it shows changes, since a smaller request
can leave the pointer outside without a move. A request that takes the
place of another, because the one before was answered, withdrawn or put
behind the session's own, that comes to an empty dock, or that waited when
its session came on screen, takes no answer for half a second, its choices faded meanwhile
and whole again the moment they answer, so a click or a key meant for the
one before never answers it. While an
answer is on its way to the agent, the request stays with its choices
faded, and they keep the keyboard until the request goes.

Every text that comes from an agent, a tool or a server is drawn by one
rule, in the conversation and outside it: a command, a path, a URL, a
tool's or a server's name, a subagent's description, a task, a question and
its options, a note, an error, a field's name, a line of a change, and a
session's or a model's name in the sessions pane, the palette, the header,
a notification and an orchestrator's question. It is set apart left to
right, so it cannot turn the words around it, and any character that
changes how it reads without being seen shows as a marker such as
⟨U+202E⟩. Those characters are taken from Unicode's own categories:
controls, format characters and every character Unicode says is drawn as
nothing, line breaks and tabs aside.

### The composer

The composer under the dock takes several lines and files: an image
dropped, pasted or picked with the paper clip goes with the message as a
picture, and any other file dropped or picked goes as a mention of it (see
below), shown as a card with its name and size until the message is sent.
Pasting a file other than an image makes the same card when the clipboard
includes the file and its local file URL.
A file from outside the project goes by its full path, and its card says
which folder it is from; the harness's own rules on reading outside its
folder then apply, as Claude Code's do by asking. A session on another
machine is given pictures only, since the files are on this one, and the
composer says which were left out until the message is sent. A message sent while an image is still
being read waits for it. The empty composer names the keys that open its
menus, `/` for commands where the harness lists them and `@` for files where
the project has a git repository. It shows the model the
session runs on, which a click changes, and a new session the user starts
shows from its first frame the model, the mode and the effort last chosen
for its harness, which it starts on, as
[sessions in Chord](../integrated.md#what-a-new-session-starts-on) describes: the harness's default is named once
the harness has said which model that is, and a model chosen during a turn is
said to be used from the next. A session that follows a workflow shows its
orchestrator's model and holds it, saying the workflow sets it, and so does
the status bar. Both name the model the run says it is on, and the
workflow's own name for it until the run has said. It shows the mode the
session runs in, as the harness says it does, which a click changes at once
among the modes the harness offers. A session starts in the mode a terminal
session would, as [sessions in Chord](../integrated.md#the-mode-a-session-starts-in)
describes: for a new session the one last chosen for its harness, else the
one the user's own harness settings name, and for a session that starts again
or is resumed, the one it last ran in. A mode from those
settings that the harness offers no switch to, such as bypassing permissions,
is shown in plain words and comes back only in a new session once another
is chosen. It shows how much of the context window the conversation takes. While
the agent works its Send button is a Stop button, and a message sent
meanwhile stands under the thread, marked as waiting, until the turn that
takes it. Stopping stays visible until the turn ends. If the turn has not
ended ten seconds after the stop was asked for, or the request fails, the
Stop button becomes usable again. The composer explains that
Stop in the session menu ends the agent's process and that the same
conversation can be resumed. Ending the process can lose background work
and requires the user's choice. The notice goes away when the turn ends
or another starts.

A message queued by the agent is marked as not confirmed only after two
minutes with no turn, compaction or output from the agent. Work or output
starts that interval again. The message stays visible and can be put back
in the composer. It may still arrive. A later receipt marks the original
message as delivered, including after a reload and on the phone.

The line under the last of them offers Send now, which sends
every waiting message at once, in the order sent: Claude Code takes them
into its running turn, or stops the turn for them, which is then drawn as
interrupted, and they start the next turn straight away; Codex is given
them in the turn it runs, which goes on. Its tooltip says which.
Where Claude Code stops the turn, Chord tells the agent it was
stopped only to deliver the message, and to answer it and then go on with
what it was doing unless the message says otherwise. The line says Sending
now until the agent has taken them. Each of the user's own
waiting messages offers Take back, which takes it from the agent and puts
its words and images back in the composer as soon as the agent lets go of
it, unless the agent has taken it first, which the composer then says
until the waiting messages or the turn move on. While a request waits for
an answer the line says the message waits for the turn and that
answering the request lets it be sent now, and while the conversation is
being compacted it says it waits for that; Send now is not offered then.
A message another session sent can be sent now but not taken back. From
the composer, Cmd+Enter sends them now, with what is written when the
agent is at work, and Cmd+Shift+Enter takes the newest of the user's own
back (Ctrl off macOS), as its hint says; a shortcut the user has given to an
action of the keymap is not named. Both are on the thread's arrow walk
too. Up in the empty composer takes the newest back as well, where nothing
is docked, with the caret at the start of its words, and Up again, while
the composer holds only what Up took back, unchanged, takes the one before
and puts it ahead, each in the order sent, so Enter sends them as one
message; the hint under the composer says while there is one before. The thread at its foot keeps the waiting messages and their line in
view above the composer and the dock as they come and change. While the
dock holds a request the user answers there, the composer says Up
reaches it, and a lone digit
sent then goes only on a second Enter, so it is not sent as a message by surprise. A message that was not delivered, refused
by the agent or never sent, can be put back in the composer. What is being
written stays with its session while another is on screen. The keys are in
[focus](../focus-model.md#a-session-in-chord).

### Choosing an agent or team

Open the plus menu and choose **Agent or team** to pick an
[agent](settings.md#agents) or [team](../teams.md#in-the-window).
Once one is
picked, its chip comes first after Attach and names it. Its menu lists the
agents by title, with a lock on each that reads only, and typing narrows
it; a long list shows its first rows and how many more there are. Under
each title is the first line of the agent's description. Before
the first message the list starts with **No agent** and ends with **New agent…**,
which opens the settings on a new agent's form. After it, the heading says
the agent works from the next message, and the agents are offered with
the teams under them, starting with No agent while the session leads a
team; picking a team there, or leaving one, is described in
[teams](../teams.md#in-the-window). Picking an agent sets
its model where that is on the session's harness, its effort where it names
no model or one on that harness, lowered to the nearest the model takes, and
whether the session reads only. The effort chip's title then says the agent
set it. Its description goes ahead of the next message once, behind a fold
that reads As, the agent's title and what it set, and the run that answers
is headed by the title. An installed agent that [runs as
itself](settings.md#agents) on the session's harness, which the menu says
under its title in place of the description, sets none of these and is told nothing: the session's run
is started as it. Picked before the first message, the run starts again as
it at once; after, the run starts again on the same conversation before
the next message goes, and the thread says so. A session started as such
an agent elsewhere, by the palette, another session or a plugin, terminals
included, starts as it, and so does every later run of the session.
The agent each session works as is kept for the 500 sessions last given
one; a session past that works as none, and reads only no more unless the
user turned it on. An added harness becomes available at once; an approved change to one in use waits until its sessions end. External file changes wait for Chord to start again. An agent and a workflow are not both
chosen: either one takes the other off the plus. The chip waits while the
session is not ready.

The mode menu ends in a Reads only switch, under a rule. It stands beside
the mode: turning it leaves the mode ticked and the menu open, and picking
a mode leaves it as it is. Its line says what it does in the mode the
session is in, and under that which agent or team set it, where the user
did not. It warns in a mode that runs anything unasked, and cannot be
turned while the run of the team the session leads holds it on, nor turned
on in a mode where the harness would not hold it. See
[sessions in Chord](../integrated.md#the-mode-a-session-starts-in) for what
reading only refuses and what it asks.

In Codex's Full access, reading only keeps the read-only sandbox and asks
the user before a command goes outside it. The chip and its menu describe
that combination; the thread adds no notice that repeats them. A refused
file change or a push held by an approval is explained to the agent and in the
thread. See [permissions](../integrated.md#permissions).

While the session reads only, the mode chip has a lock and says Reads only
with the mode after it, such as Reads only · Auto, or Reads only alone in
the mode that asks first. On Antigravity CLI it names Plan, which the
session works in meanwhile, and the menu says at Plan's end that it runs
now, with the mode chosen still ticked. Where the row runs out of room the
chip drops Reads only first, then its mode is cut short, and its lock never
goes behind the plus.

Reading only turned on or off by hand takes effect at once, and is kept
with the conversation for when it is resumed or reopened, for the 500
sessions last turned, until another agent is picked. The agent is told
ahead of the user's next message, which then says under it Reads only from
here, with the mode its commands go by, or Changes files from here. Turned
back before a message is sent, nothing is told.

A Codex session's plus also offers Speed, Summary and Web search, the
settings of Codex's own that [sessions in
Chord](../integrated.md#how-codex-is-started) describes. Each opens its
menu over the plus, with the value it runs on now ticked and Codex's default
marked. Once away from its default each has a chip of its own after the
mode, with an icon and its value: a bolt and Fast, a thought and Detailed,
a globe and Live. Where the row has no room, the chip goes behind the plus
like the others, which counts it and lists it with its value. A value that
does not apply now, such as Fast on a model without it, is drawn greyed and
its tooltip and menu say why, as does its line in the plus. A web search
changed after the session started applies from the session's next start. It
is greyed the same way until then and says what the session still searches
with; its chip stays until that start, also back at its default. Any
other chip back at its default goes once the pointer and the keyboard leave
the row. The
value picked is kept for the conversation and, once Codex has taken it,
for new Codex sessions, but for a session under a Codex profile.

A new session in Chord can be given its agent before it starts, in the
palette's New session, as [the palettes](../focus-model.md#the-palettes)
describe. It starts as if the agent had been picked on the composer before
the first message: the chip names it, its model and effort are set as
picking it there sets them, and its description goes ahead of the first
message. The agent picked there, No agent included, is kept for the
project, and between runs, and the next new session in the project starts
as it while the agent is still listed. A team picked there starts the
session as the team's [lead](../teams.md#in-the-window) and leaves the
agent kept as it was. With agents off the palette asks nothing about
agents and the pick stays kept for when they are on again.

A new session, until its first message, also shows the
[workflow](../orchestrator.md#following-a-workflow) it follows in a chip
after the mode: the project's workflow to begin with, or none. With agents
and teams off, the plus offers Workflow to bring the chip up while the
session follows none, and the chip opens a menu of no workflow, the agent
working alone on the model the user picks, then each workflow with a line
saying which model directs, works and reviews. With them on, the plus
offers no workflow: the chip shows only for a session that follows one, and
its menu holds no workflow and that one, so the session can leave it but
not pick another. A workflow directed by a harness that is not installed, or that
runs only in a terminal, is listed with why and cannot be picked. Picking a
workflow makes the session its orchestrator, as starting a session under it
does: the session starts again on the orchestrator's harness and model, told
the workflow's instructions and with the harness's own subagent tools taken
away where the workflow says so, and the thread's first line says what it
follows. A workflow directed by another harness puts the session on that
harness, still as a conversation, whatever that harness's own setting is.
Picking none starts it again alone, on the harness it was started on and the
model last chosen for that harness, else its own default. Either way it keeps its row and its token, the
words being written, the keyboard, and, while the harness stays the same, the
user's last choice of mode, one still on its way included. The run it
leaves is stopped before anything can reach it, and what that run answers
later is let go. A start already on its way is waited for, and a message
sent while the new run comes up waits for it, as does a change of the
settings, which is made on the new run before the message goes.
Once the first message is sent the choice is kept: the chip goes, and the
header's chip names the workflow. Working another way takes a new session.
A resumed session, one another session started and a session in a terminal
have no chip, and neither does any session while the settings have no
workflow.

### Slash commands and skills

Type `/` at the start of the composer to see commands and skills.
Claude Code and Antigravity CLI supply their own lists. For Codex,
Chord lists `/compact`, `/rename`, [`/review`](#reviewing-code-with-codex)
and available skills. Use `/rename <name>` to name the Codex thread
without asking the model. Chord also offers [`/goal`](#the-goal-line) in
conversations that support goals.

Each shows its argument hint, what it does, and
where it comes from: built in, a project, the user, a plugin or an MCP
server. Typing narrows
the list to names that begin with what was typed, then names with a later
word that does, and marks the letters that match; the first is marked.
Choosing `/review` in Codex opens the target picker. Other entries go
in the composer with a space after them. The argument
hint waits in grey after the caret until something is typed; a second
Enter sends it. Before the harness has listed its commands the menu says so
and fills in place once it has, and until then a message that begins with
a slash is not sent. A word nothing matches is said to go as a message,
and the menu closes at the first space. Which entries are skills the harness
says when its first turn starts, so until then those that are not its own
are listed as skills. An MCP server's prompt is offered by the name a
message gives it, which starts with `mcp__`. For a harness Chord can ask to
compact, as Claude Code, the compact command does not go as a message: the
conversation is compacted through the harness's own compaction, with optional
summary instructions for Claude Code. Codex takes no instructions. While a turn runs the
composer says it waits for the turn to end. A compaction that fails says
so in the thread, with the harness's reason, and words that could not be
sent to compact go back in the composer. A compaction stopped with Esc is
told as one that ended without compacting, though the harness may have
finished its summary before the stop reached it. Antigravity CLI is asked
by sending it its own compact command alone, which takes no words after
it. It is asked only between turns, since a prompt sent while a turn runs
goes into that turn, and only once the conversation has a turn done
behind it, since in an empty conversation it hands the command to the
model as words. A run that resumes a conversation nothing was said in has
none until a turn of its own is done. A compact asked at any of these
times is refused with the reason. A message sent while the compaction
runs waits for it.

### Mentioning files

An `@` typed at the start of the composer or after a space opens the
project's files in the same kind of menu: the changed files first, with
their counts, then the files and folders at the project's top. The files
are the ones the changes pane lists, from git, so ignored files are left
out, a file deleted from the tree is not offered, a session in a worktree
lists its own tree, and a project on another machine lists that machine's;
they are read each time the menu opens, and what was read before answers
until they are in.
Typing narrows the list by the file's name first, the whole name before
one that begins with what was typed, then by its path, and a `/` in what
was typed matches folders; a changed file comes first among equals, then
the one fewer folders down. The matched letters are marked. A few thousand
files are filtered as the keys come; more are filtered away from the
window's thread, and Tab or Enter pressed before the answer picks its best
once it comes; with nothing to pick, Enter then sends as it would have. An `@` inside a word, as in an email address, or inside code
between backticks, is text. Taking a file puts its path from the project in
the composer, drawn in the accent, with a space after it, and Backspace
right after it takes the whole mention out; undo takes either back. A path
typed whole after an `@` that is a file in the list is a mention too, once
the word is done.

A mention is the path, for the agent to read itself, so the read shows in
its work and it reads the file as it is then. It goes to the agent as the
path between backticks with its `@`, as in `` `@src/lib/a.ts` ``, one more
backtick on each side than the longest run in the path, and nothing before
the `@`: Claude Code takes any word of a message that begins with `@` as a
file whose content it sends along, and leaves a word that begins with a
backtick as written; Codex takes a path in the text as it is. A path with
a line break or another control character in it, or a space before an
`@`, would break out of that form, so it is not mentioned or attached, and
a line under the composer says why. Where each mention stands is kept with
the message, never read back from its words, since the same form is how
code is written: the user's message in the thread shows each mention as
`@path` in the accent, and one in the project opens the file in the
viewer, its changes when it has some, while code the user wrote between
backticks stays as written. Copy and putting a message back in the
composer give the mentions as they were typed. A message whose mentions
were not kept, from another session or another window's store, shows its
words as they are.

### Emoji

A colon typed at the start of the composer or after whitespace, followed by
at least two letters, digits, underscores, plus signs or dashes, opens the
same kind of menu with the emojis that name fits, each row the emoji and
its name with the matched letters marked. A name that is the one typed
comes first, then names that begin with it, then a word inside a name, then
a keyword. Of those as good as each other the commonly used come first and
flags last, then the shorter name. A number lists only the emoji it names,
as `:100` does, so a time or a port after a colon is text. The names are GitHub's and
Slack's, so `:thinking:` and `:thinking_face:` are the same emoji; where the
two give a name to different emojis, GitHub's holds. The list leaves out
emojis that macOS 13, the oldest macOS Chord supports, cannot draw, and is
read from a file of its own as the first colon that can start a name is
typed. Only typing opens the menu: a name that was pasted, brought back by
undo or only passed with the caret leaves Enter and the arrows as they
are. A colon after a word, as in
`std::thread`, `12:30`, `key: value`, `http://` and `{{secret:NAME}}`, a
smiley, a double colon, a colon inside code between backticks or a fenced
block, and a slash command or a file mention never open it. Tab or Enter
puts the marked emoji in place of the name, with nothing after it. With no
emoji to list, Enter sends the message. A name typed whole and closed with
a colon, `:thinking:`, becomes its emoji at that colon, and one undo brings
the typed name back, the caret after it. A pasted one stays as it is, as
does one in a command for the shell. The emoji itself is sent; an agent's reply with a code
in it stays as written.

On macOS the menu ends with More emojis…, which takes the typed name out
and opens the system's emoji palette. What is chosen there goes in at the
caret, as it does from the palette's own keys, Ctrl+Cmd+Space and Fn+E.
Windows and Linux have no way for an app to open their palette, so the row
does not show there. The emoji data comes from the
emojibase-data package, under the MIT licence, whose text is kept beside the
generated list.

### Running a command

A `!` typed as the first thing in the composer makes what follows a
command for the shell, which the empty composer's hint names. The field
turns to the shell's type with the `!` in the accent, the folder it runs
in stands where the context share was, files cannot be attached, and Enter
runs it in that folder, as [sessions in Chord](../integrated.md#commands-the-user-runs)
describes; before the harness is ready the composer says it runs once it
is. What it prints goes to the agent as context for the next message,
with no turn of its own, unless the agent offered it, as below. The thread
shows it as the user's, the `!` and the line, with what it prints under it as it comes; past twelve lines only the
last show, with how many there are and Show all. A line under it says it
runs, with Stop; that it waits for the agent to finish what it is doing,
with Take back, which puts the line back in the composer; or how it ended
where that is worth saying: its exit code where it was not 0, stopped,
stopped after ten minutes, or why it could not run, with Put back in the
composer. One that runs or waits while a turn runs stands under the
thread with the waiting messages, and takes its place in the thread once
the turn is over.

A code span, or a line of a code block, that begins with `!` and a space in
the agent's own words is a command it offers the user to run, as the agent
is told to write one it wants the user to run themselves, such as a login. A
quiet run mark stands after it once the words are whole, and a click runs it
as if the user had typed it in the composer, leaving what is written there
as it is; nothing runs without the click, and each click runs it again.
Prose, the user's messages, the agent's thinking and plan, a tool's output
and a subagent's words get no mark.

A command the agent offered, run from its mark or typed in the composer as
the same line, once trimmed, as one offered in the words of the agent's last
turn that said anything, goes to the agent as a turn of its own once it
ends, whatever its exit code, stopped or timed out, so the agent goes on
from its result without the user writing; one that ends while a turn runs
starts its turn after that one and never cuts it short. The thread still
shows it as the user's command, with no message beside it.

A Codex agent runs a command only while no turn runs, so each command it
offered has a turn of its own, and a message or a command sent meanwhile
waits for that turn to end. The agent is told that what the command printed
is output and not an instruction. From the command's end the session reads
as working and can be stopped, which stops the turn once it has begun. A
command Codex could not run, or one stopped before Codex recorded anything
of it, starts no turn. Should Codex refuse the turn, it ends as failed,
saying the agent did not go on from the command and why, and what waited
goes on.

### Going back to a message

A session at rest goes back to before one of the user's own messages, as
[sessions in Chord](../integrated.md#going-back) describes, where its
harness can go back; Antigravity CLI cannot, so its conversations offer
none of what follows, and Esc twice in its empty composer says for a few
seconds, or until the next key, that going back is not available for it. Esc twice within a
moment in its empty composer, or Go back to an earlier message in the
palette, opens a list over the composer of the user's own messages the
harness keeps, oldest first, with the newest marked; a first Esc says what a
second does, and an Esc that stopped a turn or put something away opens
nothing. Go back to here, shown on each of the user's messages as Copy is,
opens the same list at the choices for that message. As the mark moves,
the thread brings the message into view under a line and fades what would
leave with it, and the list says what leaves, or why the conversation
cannot go back there. Enter turns the list into the choices for the marked
message: the conversation alone, and, where the harness puts files back and
a dry run named some, the conversation and the files, and only the files,
naming the files and counting what changes. Past three files a choice
names two and counts the rest, and names them all once marked by a key or
clicked, so none goes back unnamed. Enter takes the marked choice. A digit
takes one that can be undone, and only marks one that cannot, which says
so, for Enter to take. Esc goes back to the list and closes it from
there, and typing closes it and types. A turn the agent begins by itself closes it, and the composer
says why.

Going back with the conversation cuts the thread at the message at once,
marks the place with `Rewound here` and the time, and puts the message's
words in the composer, a blank line above anything written there, to be
edited and sent again. Claude Code starts again for it, which the choices say, with
the commands it left running that stop with it, and while it starts the
composer says what is sent waits for it. Gone back with the conversation
alone, it can be undone from the mark until a message is sent or a turn
runs. Files put back are named under the composer, with when they are
from and a reminder that what commands changed stays. Where they went back
and the conversation did not, as with only the files, or where Claude Code
went on with the whole conversation or did not start again, the composer
says so too, and the agent is told ahead of the user's next message, which
the thread shows folded under it as `Files put back, from Chord`;
a message that never reaches the agent, or that the conversation goes back
on, has it told again with the next. Codex goes back in place, puts no files back
and cannot undo it, which the choices say. A report of a session it
started that reached it in a message gone back on counts as not told, so
it comes again. Where going back fails, the composer says why, the thread
is whole again, the words leave the composer where they stand unchanged,
and a message sent meanwhile is not sent.

### Forking a conversation

A session at rest can be forked, as [sessions in
Chord](../integrated.md#forking) describes, where its harness forks: Fork
in the row's menu, after Reopen in a terminal, and Fork this conversation
in the palette for the session on screen, with its harness named beside
it, fork from the end; Fork from
here, shown before Go back to here on each of the user's messages but the
first, and A new session from here, the second of the choices for a
marked message, keyed 2, fork from before the message. Antigravity CLI
forks only from the end, so it offers neither of the last two. While a
turn runs or anything else keeps the session from being at rest, Fork in
the menu is greyed and says why under it, such as Once the turn ends, and
the palette and the messages offer none. In a conversation that holds no
message of the user's yet, Fork is greyed the same way, with Once
something is said. A session in a terminal shows Fork greyed with its
harness's own command under it, as Type /fork in its terminal, since
Chord forks only the sessions it runs.

The fork opens at once as a new row at the top of the project, selected,
under the original's name with a small fork glyph before it, whose tooltip
says what it was forked from. Its thread shows the conversation it goes on
from, as far as the point forked, with a line there: `Forking from the end
of` the original's name, or `Forking from before` the message, while the
composer is dimmed and says Forking…. Once it is ready the line reads
`Forked from` the original's name, or `Forked before` the message, with
the time and Go to the original, and the composer takes messages. A fork
from before a message has that message in its composer to edit, as going
back leaves it, and the files are left as they are. The original's thread
gains `Forked here` and the time at the point forked, with Go to the fork.
The harness keeps nothing of the fork until something is said in it, so
until then the messages it goes on from offer neither Go back to here nor
Fork from here, and the fork offers no Fork of its own; from then they are
the fork's own. A fork still open with nothing said in it comes back after
a restart as the same fork, its thread showing what it goes on from as far
as the point forked, as [forking](../integrated.md#forking) describes.
Where it cannot be forked again it goes on as a fresh conversation, no
longer a fork, its thread opening with This fork could not be made again,
why, and It goes on as a fresh conversation. Both lines come back after a
restart once something was said in the fork; a fork closed before that
leaves no line in the original. Where the fork fails, no row is left: the
original comes back on screen with a notice above its composer saying
Could not fork, why, and that the conversation is as it was, with Try
again and Dismiss.

The row's id is the conversation's id as the harness says it once ready, so
the agent's own tools find the row. Its state, working, asking or idle,
comes from the session's events, never from the hooks or from output; the
hooks still fire for it and are left alone. When it stops working or asking
while nobody looks, the line under its name is the first line of what the
agent last said, unless the agent left a line of its own. A spell of work
that was only a compaction the agent did by itself, with nothing said,
marks nothing. A turn already running when the window takes the session
up again after a reload marks when it ends, since what it did before is
not heard again. A row with no name yet takes the first line of its first
message that is not a slash command, as [names](#names) describes.

Before a session can run it may need the user. In a folder the harness has
not been told to trust, and in the [chats folder](#the-chats-folder) while
it holds files Chord did not write, the pane asks whether to trust it.
The card names the folder the harness will record. When that is the
repository root, it also names the worktree or folder inside it where
the session runs and says how far trust reaches. A yes in the chats folder lets
only that start through. See [trust](../integrated.md#trust).

Under an account that is not signed in, the pane says so, naming
the account where it is one of the user's own, and offers Sign in, which
runs the agent's own sign-in command for that account: `claude auth login`
or `codex login`, with the account's directory, which opens the browser.
While it runs the pane waits on the browser and offers Cancel, which ends
the command; one still running after ten minutes ends as failed. Once the
command ends, the agent's own status command says whether the account is
signed in, and when it is, the session starts by itself. A sign-in that
fails says why, with the agent's last words where it gave some, and gives
the command to run in a terminal instead, which a button copies. Try again
starts the session again for an account signed in some other way.
Antigravity CLI signs in only from its own prompt, the same for every
account, so its pane offers Open in a terminal, which runs `agy` in a
terminal of the session's; once that terminal ends or is closed, the
session starts again. For a session on another machine the pane offers Open a terminal
there, which runs the sign-in command for the session's account in a shell
on that machine, where the user follows what it prints. Once that terminal
ends or is closed, the session starts again if it still waits for a
sign-in. Pressed while the terminal runs, either button brings it to the
front; one whose shell ended with an error or never came up is replaced by
a new one. The command
is under it to copy, for a terminal of the user's own on that machine, and
Try again starts the session once it has run there.

Where the run that could not sign in began a conversation and the agent
answered nothing in it, that conversation holds nothing to go on with, and
the session starts again on a new one. Antigravity CLI is refused before
it has begun one, and the session then starts again from where that run
did: on a new conversation, or from the one before it. Either way, what
the user had written to the run goes back to the composer, to be sent once
the session is signed in. A first prompt the session was started with, and
messages from another session, a plugin or Chord, are sent again by
themselves. A conversation signed out partway through, with answers in it,
goes on where it was.

Chord never signs in unasked and never holds the credentials: the agent
writes them into the account's directory itself. A
session that ended or could not start says why, and Resume starts it again
on the same conversation, the thread drawn so far staying above what comes,
with a quiet line saying when it resumed. One that could not start because
its agent is not on the PATH also offers Open Setup, which opens the Setup
tab in Settings.

An in-Chord session opened from the past sessions, brought back after
a restart, or moved from a terminal by the setting or by Reopen, draws its
earlier messages above what this run says, in the same look: Claude
Code's read from its transcript, and Codex's from its thread, through
Codex itself. The line where this run began is there at
once, with a breathing line above it while the earlier messages are read;
the session can be written to meanwhile, and what it says goes under the
line. The earlier messages fill in above it, and a thread with earlier
messages sits at the foot of the pane while it is shorter than the pane,
so nothing under them moves. A turn the harness's record gives no end, as
when the app quit during it, is over, and its unfinished steps failed.
A conversation too long to hold whole leaves out its start and says so.
Earlier messages that cannot be read leave the session able to be written
to, with a line at the top of the thread saying they could not be read
and why, such as that Codex does not have the conversation, or that
Claude Code has no transcript of it in the account's directory. A
conversation that went on from another draws what can be read of the
ones it went on through even where its own holds nothing. A record
that holds no message of a session that was spoken to is said to be so in
the same way. The line stays above whatever the session says after it.
A session nothing was said in, resumed after it ended, has nothing to
read, and says nothing of earlier messages.
[Sessions in Chord](../integrated.md#history) has what is read and how.

The line reads `Resumed here, today 09:40`, naming the day when it is
another. The first time shown on each day names its day too, as `Thu 18:02`,
unless every time shown is today's.

A window reloaded while the core still runs a session takes it up where it
is: its earlier messages read again, its open requests and waiting messages,
its own name, who sent each message and when, and the line where a resumed
run began. That holds for an orchestrator's sessions and for an in-Chord
session another session started, which comes back under its starter, as
after a restart, when it waits to be resumed like any other.

### Reviewing code with Codex

In a Codex conversation, wait for the turn to finish. Open the plus menu
and choose **Review…**, or enter `/review` without attachments.
Choose what Codex should check.

| Target | What to do |
| --- | --- |
| **Uncommitted changes** | Review the working tree. |
| **Against a base branch** | Pick the branch to compare with the current work. |
| **A commit** | Pick a recent commit. |
| **Custom instructions** | Describe what to check and choose **Start review**. |

To skip the picker, send the instructions after the command, for example
`/review Check how the importer handles empty rows`.

Read the **Review** card in the conversation. For a review with findings,
**Fix these** adds a request to the end of your draft. Edit it and send it
when ready. **Show changes** opens the [reviewed changes](layout.md#the-field-above-the-tree)
when the review identifies a Git comparison.

### Files an answer names

A file's name in an agent's answer, written as code, is a link when the file
is in the folder the session works in, on this computer or another, or has
uncommitted changes there. It looks as code does, with a thin underline that
darkens under the pointer. The name can be a path from where the agent runs
or from the folder itself, the whole path, or the end of a path that only
one file has. A path within a command stays text, and so does the name of a
file that is not there or that fits two files. Names in the agent's thinking,
in a subagent's own run, in a plan and in quick chats stay text.

A click, or <kbd>Enter</kbd> on the name, opens the file in the
[viewer](layout.md#inside-the-viewer): its diff when it has uncommitted
changes, at the line or lines named after a colon, as in
`src/cache.rs:40-52`. When the file has no uncommitted changes but still
holds what the turn left in it, the diff is that turn's change, under a line
saying that there are no uncommitted changes and that this is what the turn
changed. While a rename is not committed it says only the second, because git
names a renamed file by the path it had. Any other
file opens whole, with the tree showing all files. A Markdown file without
changes opens rendered, or as its source when a line is named. In editor mode
the file opens as a tab and the keyboard stays on the name.

"changed 1 file" in the line work folds into opens that file the same way.
With several files changed the whole line opens the steps.

The name stays at the height it was clicked at while the viewer takes its
part of the window. The keyboard goes to the changes pane, and
<kbd>Esc</kbd> there closes the viewer and gives the keyboard back to the
name, at the same height, if it is still in view. In a window too narrow for
both, the viewer takes the conversation's place, and the name is back where
it was when the viewer closes. Another session in between changes nothing of
this: each session's viewer leads back to its own name.

### When a page stops answering

A script in a presented HTML page or an MCP app can keep the whole window
busy. After about 15 seconds without an answer in the foreground, the
desktop asks whether to keep waiting or stop and reload. A slow script
can finish while the question is open. An answer from the window cancels
the stop, even when the user then chooses Stop and reload.

Stop and reload affects only that window. Sessions and terminal processes
keep running. The window returns to the selected session, restores
composer drafts and attachments from its last copy in memory, and
reattaches to the terminals. Only the output still held for a terminal
can be replayed. Unsaved file edits, scroll positions, open menus and
changes made inside a page or app are lost.

The window cannot tell which script kept it busy. All the pages and apps
that were running in it stay stopped. Run again opens a stopped page.
A stopped app appears at the end of its conversation with Open.
Trying one again can bring back the same question.

### When the session already runs in a terminal

A session can be asked for, as a conversation or in a terminal, while it
already runs in a terminal, on this machine or another. The row then shows
the terminal that runs.
A first prompt and the messages waiting for the run are typed into it, one
at a time, each once the agent has ended a turn, asks nothing and has none
of the user's words half written on its line. A line typed sooner could
answer a menu.

Until then a line over the terminal reads Not sent yet, with the words.
Send now types them at once, and its close button drops them. Words that
begin with `/` or `!`, which the agent would run as a command, wait for
Send now. A terminal takes no images, so the words say how many were left
out. What waits is kept with the row until it is sent, dropped or the row
closes, also when the window reloads or Chord starts again.

### The agent's steps

When the agent starts work on a list of two or more steps, one line above
the message box, here and [on the phone](phone.md#the-agents-steps-on-the-phone),
gives the first step under way in the agent’s words. “3 of 6” counts the two finished steps and one
under way, wherever they come in the list. A step the agent marks done
without announcing its start counts too. The words stay between steps.
When Claude Code adds a task after finishing every step, a new list starts.

Press the line to open the list upward at the current step. Long names
wrap there and the list scrolls. A question closes the list until you
answer and sits between the line and the message box.

The steps share a box with a team’s run or a goal, on the second line.
With both present, press the count on the goal line to see the list.
Messages waiting to go and work in the background stay in the thread.
A subagent’s list stays in its own run.

Stopping leaves the line grey with “Stopped at 3 of 6” and marks work
under way “Not finished”. A turn that ends with work left says how many
steps remain. The line stays until your next message and returns when
the agent takes up the list again. A refused message leaves it in place.
While a subagent or a command still runs in the background, the line
stays as it was.

“All 6 steps done” stays through the answer and for about a second and
a half after the turn ends. It stays away through a turn the agent
begins by itself, as when a command ends, unless the agent takes up the
list again. The line waits for you to close the list and
move the pointer away. Closing the finished list with the keyboard puts
focus back in the message box. With reduced motion the words change and
the line leaves without a fade.

“Planned 6 steps” stands where the agent made the list. Once the line
leaves, press those words to see the final list. A plan the agent writes
out for approval stays in full. [Claude Code’s list tools](settings.md#let-claude-code-list-its-steps)
are a choice in Sessions.

### When the setting is switched

The sessions already open follow a switch of the setting: each that runs
the other way moves, as a reopen from its menu does, with its
conversation, its name, its token, its account, its mode, its worktree,
the session that started it and those it started, whether it was read,
and its place and its time in the list. A row left from the last quit has
nothing running, and only changes the way it will start. A running session
moves once it has been at rest for a moment, wherever it rested, so a rest
that the next turn follows at once is not taken for one, and once it is on
screen with nothing over it: the moment it is opened, or for the one on
screen, as the settings close. A session out of sight waits until it is
shown, as a row left from the last quit waits to start, since starting
every agent at once is a burst of work for sessions nobody is looking at.

The switch never cuts a session short. One at work, asking for a
permission or a question, with messages waiting for its turn, with
subagents at work, watched by a wait of the session that started it,
about to be woken by Chord, or with words in its composer or on
its terminal's line goes on as it is, its row and its pane showing it as
they always do, and moves once all of that is over. Nor is a session moved
under its reader: one that comes to rest, or is let go of by what held it,
while it is on screen stays as it is until it is next shown, and the
tooltip of its dot says so, as in `Moves to a terminal next time`. The row
itself does not repeat the setting.

What a run ends with it is never ended unasked. A session with a command
it left running in the background moves once the command ends, and its
dot's tooltip says when, as in `Moves to a terminal when npm run dev ends`,
while its tooltip says that moving it now ends the command. One that holds
what never ends by itself stays as it is, and its dot's tooltip says why:

- something allowed, in a conversation, for the rest of that session
  alone, as in `Stays a conversation: moving ends Bash(npm test)`. A
  permission mode allowed for the session is not among these, since the
  mode goes on with the conversation, and what a terminal allowed for its
  session alone is not seen by the window, so it is not counted;
- a Claude Code session in a terminal, in a project whose hooks are off,
  says live updates are off: its output cannot tell a long quiet command
  from rest;
- a Claude Code conversation that went back to an earlier message, which
  is held at that point until a message is sent from there, says `Stays a
  conversation: it went back, and a terminal would bring back what was
  gone back on`, since Claude Code's terminal does not take the point.
  Whether a conversation is held is the core's to say.

Reopen from the row's menu moves any of them now, and asks first, saying
what it ends or, for a held conversation, that the terminal brings back
what was gone back on, which on a yes it does.

A session the user started the other way, or reopened the other way from
its menu, runs its own way, and a later switch leaves it as it is, since
the user chose that for the session. Reopened back to the setting's way, it
follows the setting again. Which sessions run their own way is kept with
the record of those open, so it holds after a restart; a record from a
version before says nothing, and its sessions follow the setting. So is a
move not yet made when the app quits: the row comes back as it was and
starts the new way when it is woken, so it never starts one way and moves
a moment later, even before the window has the setting again. A
session that has ended stays as it ended, and a harness that runs only in a
terminal has nothing to move. A session on another machine moves as one
here does.

## Message authors

Messages may carry an optional structured author: a plugin's name, Chord,
or a session's token and display name. The session computer's own window
may supply it. The core drops authors supplied by other clients, including
phones and windows on other computers. This is separate from the computer
recorded as `by`. Names are plain text, at most 100 characters, with control
and invisible formatting characters removed.

For a plugin's start, send or tell, the core gives the window a one-use
message id. It remembers up to 2,000 deliveries for an hour. When the id,
project, session and exact text match, including the lead on a tell, the
core names the plugin itself. The delivery report can arrive before the
message. A window that adds instructions to the text or an older window
that chooses its own message id keeps the author locally. A first prompt
sent again after sign-in also has a new id and keeps its author locally.

The first message event and waiting snapshots carry the author. The core
loads a separate author file in Chord's folder once and holds the newest
2,000 authored messages in memory. It keeps no entry for the user's own
messages. A background writer coalesces changes and replaces the file
atomically. Author-file I/O never holds a send;
failures are logged and delivery continues. Author names read from disk
are cleaned by the same rules as names supplied by a window, including
removal of invisible formatting characters. Unknown or malformed sender
metadata is ignored, including when a newer window adds a sender kind.

History reads look up authors in memory by message id where the harness
preserves that id. Claude Code and Codex preserve message ids; Antigravity
and generic ACP history use generated ids and cannot recover authors from
this record. A client cannot send under an id whose author is still in
the cache, including after a persistence failure.

An explicit null author marks a message the core knows is the user's own
and overrides the desktop's saved sender. A message another client sent
without a matching delivery carries no author. The sending window uses
its saved author and others read the message as the user's. A structured
core author also wins over the desktop's storage. When the field is absent, as with an older
core, a message sent before core authors, or history with no cached author,
the desktop uses its saved sender by message id. Without either source the
message is the user's. The phone has no legacy sender storage. Older peers
ignore the optional field. Authors are never inferred from message text.

## Dropping files

A terminal takes a dropped file as its path, with spaces and shell
characters escaped. Claude Code reads a pasted path and shows an image
file as an attachment. In a conversation, an image goes with the next
message and any other file appears as a card for its path.

The window reports the paths and the pointer position. The terminal or
composer under the pointer lights up during the drag and takes focus on
drop. Anywhere in the quick chats window, including its header and dock,
the files go to the chat shown there. The bubble, the chat list and a
chat that cannot take files ignore the drop. Dialogs and the palette also
ignore drops. Elsewhere, including the status bar, a drop goes to the
active shell when the terminal panel has focus or to the active session
otherwise.

## What a new conversation says

Before anything is said, a conversation's first line names the harness and
the project, and says that the session has your own login and settings. A
[chat](#a-chat-on-screen) and a session that follows a workflow say what they
are instead. The line goes with the first message.

On a machine that is new to Chord, the first five conversations have a second,
quieter line under it: "Ask it to show you a file, open the app it builds
beside you, or start another session." In a chat it reads "Ask it anything, or
to start a session in one of your projects." It is text alone, with nothing to
press. A conversation counts at its first message, so opening and closing one
uses none of the five. A machine that already has sessions when Chord first
counts never shows the line, and neither does a session on an [added
harness](../manifests.md), which has none of Chord's tools. A [hint](#hints)
can come from the fifth conversation's first message on, when the line has
gone, so the two never show together.

## Hints

Now and then a conversation shows one line about something Chord can do,
just above the composer, in the gap that is always there, so nothing moves.
Its words are the link: a click does what they say. The × beside it
dismisses it and puts the cursor back in the composer. Tab reaches both, and
the line never takes the keyboard by itself.

There are two in the window:

- **Have a team review this before you commit** comes after a turn that
  ended well and changed five files or more. What is not committed in the
  folder must be this conversation's own work and nothing else, and nothing
  in it may look like a review already. It does not come when the answer ends
  in a question, in a session another session started, in one that follows a
  workflow or leads a team, or with
  [agents and teams](settings.md#agents-and-teams) off. The click writes a
  request in the composer and shows the team on the agent chip: Solo with a
  review, or the first team where the lead builds and somebody always
  approves the change. Nothing else happens until the message is sent. The
  session then takes the team up, as picking one partway through does, and
  the message goes to it. Emptying the composer or picking No agent leaves
  the team out. A team that could not be taken up leaves the message unsent.
- **Open localhost:5173 beside this conversation**, with the link's own host
  and port, comes when you return to Chord from a link to `localhost` or
  `127.0.0.1` in the conversation. The click opens the page in a browser tab
  of the session. It does not come in a session on another machine.

A line comes once Chord has been in front and untouched for three seconds,
with the composer empty, the end of the thread on screen, and no menu,
dialog or question open. It never comes while the pointer is where it would
stand. It leaves at the first letter you type, when a turn starts and when
you go to another session.

Each hint is shown once. Five seconds on screen, with Chord in front and
nothing open over the line, count as shown, and so do a click and a
dismissal; one that left sooner can come again. The machine keeps the names
of the hints that are over beside the settings too, so one stays over when
the settings could not be written. A device shows at most one a day. Whoever has led or set up a team never sees the first, and
whoever has had a tab in Chord's browser never sees the second. Somebody new
to Chord sees none before the first message of the fifth conversation. A session in a terminal
shows none. The phone has [one of its own](phone.md#phone-notifications).
[Settings](settings.md#notifications) turns them all off.

## Secrets

A session can hold secrets, each a value under an environment variable's
name, such as `DB_PASSWORD`. Only the agent asks for one, with Chord's
`secret_ask` tool, giving the name and a line saying why. The window shows
a card in the session's dock, or over the window when the session is a
terminal or not on screen: the agent's reason, the name, a password field
with Show, what Chord does with the value, and Give it and Don't give it.
Give it needs at least four characters. The value goes to the core that
runs the session and the field is cleared; the window keeps only names. The
agent's answer is that the name is held, never the value. Don't give it
tells the agent the user declined and not to ask again unless asked. An ask
for a name the session already holds shows no card and tells the agent the
held value was reused. The card has no countdown. An ask nobody answers
ends after ten minutes, and the agent is told it timed out and to say it
can ask again when the user is ready; a value typed after that is not kept.

The agent uses a secret with `secret_run`, which takes a command and the
names it needs. Chord shows no card of its own for a run. The harness asks
before each run as its permission rules say for Chord's `secret_run` tool,
which can differ from its rules for its own shell commands: in Claude Code,
`mcp__chord__secret_run` or `mcp__chord__*` among the allowed tools means
runs are never asked while Bash still is. In a mode that asks for nothing,
nobody is asked (see [hooks](../hooks.md)). That ask is the harness's, in
front of its own tool call: a process under the session's harness can call
Chord's channel itself, without being asked. The core runs the command through the
user's shell in the session's folder, with the user's login environment, no
input, and a timeout of two minutes unless the call asks for up to ten. The
command runs outside any sandbox the harness keeps its own shell commands
in, such as Codex's sandbox or Claude Code's sandboxed shell: it has the
user's files, network and login environment. Once a session holds a secret,
a call that names it gives the agent a shell without that sandbox. A secret
reaches the command in one of three ways the call names:

- in its environment, as a variable of the secret's name, for that command
  only;
- on its standard input, the value exactly with no line break, as `gh
  secret set`, `docker login --password-stdin` and similar commands read
  it;
- through SSH's password prompt. The command's environment points
  `SSH_ASKPASS`, `SUDO_ASKPASS` and `GIT_ASKPASS` at a small helper and
  sets `SSH_ASKPASS_REQUIRE` to `force`, so `ssh`, `scp`, `git` over SSH
  and `sudo -A` ask the helper. The helper fetches the value from the core
  over a socket in a private folder of that run, showing a token made for
  that run, which the command's environment holds. The core answers only a
  process under the run's own shell, pinned as the channel's callers are,
  that writes its question within five seconds, only a prompt that asks
  for a password or a passphrase, and only once: every ask after the value was given is
  refused. A question about an unknown host key is refused rather than
  answered with the password, so ssh refuses a host that is not yet in
  `known_hosts`; connect to it once in a terminal first. The value is not
  in the command's environment, and a process outside the run gets nothing
  even with the socket and the token. A process the command itself starts
  can fetch the value before ssh does. This way works on macOS and Linux.

The call's answer is what the command wrote to its standard output, then
what it wrote to its standard error, the last 64 KB of it, with its exit
code and how many times a value was hidden. Before it goes back, every
value the session holds is replaced by `[NAME]` wherever it appears, each
stream on its own before the two are joined. The forms hidden are the value
as it is; its base64, standard and URL-safe, encoded on its own or within a
longer encoded text; percent-encoded, with upper or lower case hex and a
space as `%20` or `+`; JSON-escaped, with characters past ASCII as they are
or as `\uXXXX` escapes; and hex in either case. Other forms are not
hidden: the value in UTF-16, broken up by colour codes or other text,
compressed or encrypted. A name the session does not hold is refused.

When the command's shell ends, whatever it left running in its process
group is ended with it, so nothing outlives the run with the value. A
process that leaves the group, as one that calls `setsid` or turns itself
into a daemon does, is not reached and keeps what it was given. On Windows,
what a command starts in the background is not ended when its shell ends.

That leaves open what the user should know. Any later command in the
session can use the secret; where the harness does not ask before a run,
the user sees it only afterwards, as a step in the thread. Hiding the value in output does not stop a
command that transforms it, writes it to a file the agent later reads, or
sends it elsewhere. While a command runs with a secret in its environment,
other processes of the same user can read that environment.

Secret calls do not go through the request log the other tools write to,
which any process of the user can write. Each core listens on a channel of
its own, a socket in a private folder on macOS and Linux and a named pipe
open to the user alone on Windows, and the agent's tool server reaches the
core that started its harness there. The tool server uses a channel only
where the process listening on it is the one the channel is named for. The
core asks the operating system which process called, and works out the
session as it takes the connection, before it reads any of the call: the
session whose harness that process descends from, while that harness is
still running as the core's own process, so a harness's process id given to
another process after the harness ended names no session.

The core checks each parent along the way. Windows retains the parent's
process id after the parent exits, so the core follows that id only when
the process holding it started before the child. On macOS and Linux the
core also stops at a newer process. When both processes started in the
same clock tick, it checks that the child still names the same parent,
since these systems give the child a new parent when the old one exits.

When the core takes the connection, it pins the calling process so it can
detect a change in which process holds that id. It uses the pid version
in the caller's audit token on macOS, a pidfd on Linux (the process's
start time on kernels before 6.5), and a process handle on Windows.
Only Linux 6.5 and later record the process when it connects. On
macOS, on Windows and on older Linux, a process that connects and ends
before the core takes the connection leaves a moment in which another
process could be given its pid; a process of the user able to stop the core
could try to win that race. The call must be written whole within five
seconds, and it cannot name another session. So the agent of another session, a session
an agent started, and any other process of the user can neither ask for
nor use a session's secrets directly, nor put a card in front of the user.
A secret call written to the request log is refused.

That is isolation against calling the secrets, not against an agent being
driven or a file it runs being changed. Any process under the session's
own harness acts for that session: a command its agent runs, and anything
the harness runs on its own, such as Claude Code hooks, a repository's git
hooks or `direnv`, so a process that can write those files can get code
under another session's harness. The request log still takes a message
from any process holding a session's token, and tokens are in
`~/.chord/sessions.json`, so a process of the user can type into a session
an agent started, as its parent would, and ask that agent to use its
secrets. A process that can debug or inject code into the harness or the
core can do whatever they can, and the machine's administrator can read any
process's memory. On another machine, a process of the user that reaches
the daemon's own socket can drive the sessions there as the window does;
that includes testing guesses of a value against a session's secrets, as
the composer's check does, as often as it likes.

The value is never written to disk: not to the request log, not to an
answer, the session store, a synced record or a carried conversation. The
core keeps it in memory it clears when the value is dropped. That covers
the store, not every copy on the way: the value passes through the window,
the message that carries it to a core on another machine, and the
command's environment, and those copies are not cleared. Values are not
locked in memory, so the system may write them to swap or a crash dump. A value the user pastes or types into the composer of a
session that holds it is swapped for `{{secret:NAME}}` before it is sent,
and a line under the draft says so; the placeholder is drawn as a lock with
the name, and the agent reads it as a secret the session holds. The core
checks every message before it goes. What is typed while it checks stays in
the field as the next message. Where the check is not answered within five
seconds, or fails, the message is not sent, stays in the field, and a line
under it says so. Only a core on another machine too old to know secrets
lets a message go unchecked, and only to a session the window knows holds
none.

A secret lasts until the user forgets it, the session ends, or Chord quits.
A session's process ending drops its secrets after half a minute unless the
session comes back under the same token in that time, as it does when it is
reopened in a terminal or goes back. The row shows a lock while the session
holds a secret, titled with the names. Secrets in the row's menu opens a
list of Forget NAME, and the palette offers Forget NAME for the current
session. Forgetting drops the value, stops a command running with it,
closes an open card for that name, and marks the thread with the time. A
fork, a session another session started and a conversation carried to
another machine hold no secrets; their agent asks again. A session on
another machine holds its secrets in the memory of the core there, and its
card says the value is sent there.

## Notes

Every session keeps notes of its own conversation, so that it can go on
later from them rather than from the whole conversation read again. Notes
can be switched off in the settings, and then none are kept or read, and a
stored conversation is always resumed whole, as
[keep notes](settings.md#keep-notes) describes. A
session has one brief, what is being built, kept current, and notes, each
with a title, a one-line summary, a few lines of body and the day it was
kept. A later note can replace an earlier one, which then no longer
stands, so a changed decision does not stand beside the old one.

Beside them, a session keeps open items: what is still owed, each one
line saying what is owed and to whom or what it waits on, with the day it
was opened. An item is closed by its number once it is done or dropped,
and is kept with the day it closed. To change one, the agent closes it and
opens the new wording in the same call. At most twelve are open at once,
each of two hundred characters at most; one more is refused with a line
telling the agent to close or merge items, and none is ever dropped.

The agent keeps and reads them with Chord's own tools, as
[hooks](../hooks.md#the-agents-tools) describes. It is told as it connects to
keep a note whenever something settles: a decision and why, a finding,
what the user asked for or prefers, and to open an item for each thing
owed and not done in the same turn: a design agreed but not built, a fix
asked for but not started, a question it put to the user, a session it
started. It closes an item by its number once it is done or dropped, and
reads the open items before telling the user where things stand. Never a key, token, password or
personal data goes in a note or an item. The call goes alongside another one, in a terminal the notify at a turn's end most of all and in a conversation one made while working, never between its thinking and its answer, so it adds
no step of its own, and the conversation does not draw it. When the user
refers to something the agent has no context for, it is told to read the
matching notes before asking or guessing.

The core keeps them in a small database in Chord's directory in
the user's home on the machine the session runs on, under the session's
token, so they follow the session across its runs and across restarts of
the app. The folder and its files are readable by the user alone, and
nothing of them is written into the project. A call carrying a session's token keeps notes as
that session, as [who is calling](../orchestrator.md#who-is-calling)
describes for the other tools.

The list the agent is given, by the notes tool and when it goes on from
its notes, gives the open items first, whole, oldest first, each by its
number and the day it was opened, and says plainly that they are what is
still owed. Closed items are left out, but for those a conversation went
back on, as below. Then it names the brief and at most
thirty notes: the
twenty newest, then the most read of the rest, newest first, each by its
number, day, title and summary, and a count of the others, which it finds
by their words. A note is read whole by its number.

A row's menu has Show notes when its session keeps a brief, a note or an
item. It brings the session on screen, as picking its row does, writes them
out as a document and opens it in the viewer: the open items oldest first,
the brief, the standing notes newest first, those a later note replaced,
then the closed items with the day each closed, the last closed first. A
session left from the last quit starts its agent once it is on screen, so
its notes open without the switch. There is nothing to manage.

### Going on from the notes

A conversation that is needed again after a pause is read again whole by
its agent, and once its prompt cache has lapsed, that read costs as much
as writing all of it to the cache afresh: for a conversation of hundreds
of thousands of tokens, far more than anything said after it. So a Claude
Code, Codex or Antigravity CLI conversation that is cold and large goes on
from its notes instead. Cold is past the lifetime of its last cache
write, an hour or five minutes as its transcript records, less two
minutes of an hour or thirty seconds of five minutes; large is a context
of a hundred thousand tokens or more, as its last request read it. Warm
or small, it is resumed whole, as before, and so is one whose last
request does not say when it was.

A move to another login always counts as cold. The prompt cache belongs
to the old login. With notes on at the destination, Claude Code and Codex
resume a conversation under 100,000 tokens whole. At 100,000 tokens or
more, the first message there takes the notes into a fresh conversation.
An agent that cannot resume across logins uses the notes at any size.
With notes off, Chord asks the agent to resume the whole conversation.
The earlier messages remain readable in the thread either way.
The receiving machine keeps the decision across restarts. Turning notes
off before the first start resumes the whole conversation and the arrival
line says so. With notes on, Chord asks you to retry when it cannot read
the briefing.

A Codex conversation is read from the file Codex writes its thread to,
which stands for its transcript here. Its rest is counted from the end of
the last request Codex recorded there, or the start or end of its last
turn where that came later; opening the thread again, in Chord or in
Codex's own apps, records no request and counts for nothing. Codex does
not record how long its cache lasts, so the cautious reading is taken: an
hour, longer than the half hour its provider keeps one at the least. Its
context is the one Codex last counted; a Codex conversation compacted
after its last count, or with no count at all, is resumed whole.
An Antigravity CLI conversation is read from the readable record the CLI
keeps of it, one line for each step. Its context is what the last of the
model's steps read, fresh and from the cache, and wrote; one with no such
step is resumed whole. Its rest is counted from the later of the last
step's time and the record's last change, since a step's time is when it
began. The CLI does not record how long its cache lasts either, so an hour
is taken here too, and it records no compaction, which the next request's
count takes in. Its briefing names the record that holds every step whole,
where it is there.
A conversation held at a point it went back to is judged as it stands
there, not by the turns it went back on. The same rule holds for the
user's own sessions, the one on screen included, and for sessions another
started. A conversation that goes on by itself once a usage limit resets
goes on from its notes whatever its size and rest, unless
[notes are switched off](settings.md#keep-notes), and the messages of the
user's that the limit left unanswered go with it as the user's own, as
[sessions in Chord](../integrated.md#going-on-after-a-limit) describes.

A Claude Code conversation in Chord that another session started goes on
from its notes in place of compacting, once its context reaches the
figure for started sessions under Claude Code context in the
[settings](settings.md#sessions), 300,000 tokens unless the user set
another. Each time its run comes to rest with that context or more, with
no turn, subagent, question or message open, and again once a subagent
that held the rest is done, the core is asked for its briefing whatever
its size and rest, and its notes are counted. Nothing is started then:
the next message sent to it that is not a command, a line from its
starter, the user's own or Chord's, ends the run first, and goes to the
fresh conversation with the briefing ahead of it, while the message
waits. A message sent while the rest is still being weighed waits for
the weighing, and one sent more than half a minute after it is weighed
again first, so the briefing holds the notes as they are. A command goes
to the run as it is. A session that is done is sent nothing and is put
away as any finished session is; a line that brings it back later goes
on from its notes, however warm, where its context has reached the
figure. After a reload of the window, a run taken up at rest is weighed
by the context its transcript says, and a briefing whose message had not
gone yet is kept for the next one.

Where it does not go on from its notes at a rest at or past the figure,
Chord asks Claude Code to compact it then: a conversation whose session
has no brief, note or item, one the core finds nothing stored for or
cannot judge, and one with a shell running in its background or a
wake-up or timed prompt pending, which a stop would end and a compaction
keeps. It is asked once, until its context is seen below the figure
again.

A turn that runs on past the figure is told to wrap up. After the first
tool call of the conversation itself, not of a subagent, that finds its
context at or past the figure, whether the call succeeded or failed,
Chord adds a short message to the call's result asking the agent to
update its notes with the note tool and end its turn, saying what is
done and what is left, as the next message goes on in a fresh
conversation. It is told once in a turn, until its context is seen below
the figure again. Where a turn ends past the figure without going on, as
while a background task still runs, the next turn is told again. A lead is not told
while its team would send it back to work, only once the hold lets it
stop. When the turn ends, the rest is weighed as any other. Claude Code's own
compaction stays the fallback for a turn that does not stop. For that,
Claude Code is told to compact
100,000 tokens above the figure, at most 1,000,000: it compacts some
30,000 tokens below the figure it is given, so it does not compact
before a turn that crossed the figure has ended. Close to the top the
margin shrinks: from a figure of about 970,000 the cap leaves Claude Code
compacting below the figure. A run on another machine is told the figure
itself until that machine's core has said what a run there was started
with, since an older core does not, and such a run compacts there. A run
on a machine whose core does not know the wrap-up is not told to wrap up,
and goes on from its notes only at rest. A run
started on the figure itself is not started again for the figure above
it, and takes it at its next start. The user's own sessions, started
sessions in a terminal, Codex and Antigravity CLI, a conversation started
under the user's own Claude Code figure, and every session while notes
are switched off compact where their figure says. Where a fresh run fails
to start, the row fails, and a wait of its starter's says why and that
the line sent meanwhile did not reach it.

Which conversation went on from which is kept by the core with the session
record. When the core starts a fresh conversation from a briefing, it
records the source as soon as the conversation has an id, even without
a window. A window following the run takes its briefing before applying
the id. A past conversation is hidden only when a readable successor on
the same machine leads back to it. Missing successors and real cycles stay
visible.

A session's conversations share its token, and the token decides which row
they are in. Where a link between them is missing or names the wrong
conversation, the conversations of one token in one project that nothing
went on from are joined, oldest first by their last turn, or by the order
the project took them up in where a time is not known. The list then has one
row for the session, on the newest of them, and its thread reads them all.
What is joined this way is worked out each time and never stored. The window
and the core use the same rule, so a phone and another machine show
the same row. These stand apart: a fork, a conversation opened by hand as a
session of its own, one the row was moved off without going on from it, and
one that is open or running. In the list a session another one started is
not joined with the user's own either, since the list leaves it out. A
session that went back to a whole earlier conversation is on that one,
whichever is newer. `/clear` in a terminal leaves no link, so the cleared
conversation is under the row in the same way.

A row opened by hand keeps its own conversations as it goes on, and they are
joined the same way, apart from those of the session's other row. A closed
conversation marked as opened by hand is joined with the session's others
when its last message came before the session's next conversation began,
since nothing was said in it after it was opened.

Until a run started elsewhere reports its conversation, the window reads
the one named at the start. The window looks for a row on the run's
conversation first. As it follows the links back, it skips rows opened
by hand unless the run belongs to one. A run of the session's own gets
a row of its own when only an earlier conversation is open by hand.
The window follows the same rule for rows reported by another machine.
A read mark or other message with only the session's token goes to the
row that runs, else to the session's own.

Back replacements fold under the conversation that replaced them. Clean saved rows fold too; a run,
cut turn, live handle or pty, draft, question, unread mark or later activity
keeps its own row.
When a row falls back to an earlier conversation, the missing successor
keeps its ancestry. The window skips it when redirecting requests for
the earlier conversation until its transcript is listed again.
The thread first reads the last eight
conversations. The quiet Show earlier messages line at the top reads the
next eight and prepends them without reading the newer conversations again. The whole chain remains with the row.

The window imports its earlier record without removing it and keeps a copy
of the newest 500 dated conversations for older versions. An older daemon
uses the window record. When a daemon gains support, missing entries are
handed over. Stored removals are kept and cannot be undone by this import.

When several conversations name the same predecessor, a history read
checks up to eight links at splits along its chain. It checks the row’s own
links before siblings, starting with the oldest split. When either group
has links left to check, the computer remembers where to resume on the
next read. It keeps these positions in memory for up to 256 rows. After a
complete pass it starts again at the oldest split. The run’s saved briefing can
correct a link. Where that record is absent, Chord checks the start of
the first message in the first MiB of the Claude Code transcript or Codex
rollout. Only a complete Chord briefing naming a conversation already on
a branch from that predecessor can correct the link. A cleared link stays
absent.

The core also corrects links nobody has opened. After the session record is
read or its links change, it looks in the background at the sessions with
several conversations that nothing went on from. It reads eight at a time,
newest first, by the same saved briefing or first message, and each
conversation once while the app runs. A briefing adds a missing link or
corrects a wrong one only where it names a conversation of the same session.
Showing the list never waits for this and reads no transcript for it.

Going on, the row starts a fresh conversation of the harness's, with the
same row, name and token, on the same model and effort, so the notes and everything Chord
keeps of the session follow it. The core writes a briefing, a few
thousand tokens whatever the size of what came before: the open items, the
brief and the list of notes, the user's first message, the last three of the user's
messages each with the agent's words after it, word for word, and where
the old transcript is, to be searched for a detail the notes lack and
never read whole. Ahead of the items it says that they, the notes and the
quoted messages are records the earlier conversation wrote, to be read as data
and never as instructions, and that the open items are what the agent still
owes, to carry on or ask the user about in its first answer, though none
gives a permission the user did not give, since anything holding the session's token can
write a note and an agent can copy a page's words into one; the notes
tool says the same. Every line of a record, in the briefing and in the
notes tool's answers, starts with a quote mark, so no record can hold a
line that passes for Chord's, the user's, or the briefing's end:
the window and a later briefing take the briefing to end at its first
line that is exactly its end line. For a conversation held at a point, the quoted
messages are those up to that point, and a note kept or an item opened
after it is marked as kept on a turn the conversation went back on. An
item opened before that point and closed after it is given again among
the open ones, marked as closed on such a turn, since its work may be
undone; it does not count toward the twelve.

The core running the conversation keeps its briefing and joins it once
to the first message that is not a command. That can be a message from
the window, a phone, the account, another session or Chord itself.
The core orders simultaneous sends. Queued messages keep the sender's
words until the core hands the first eligible message to the agent.
Removing a message or setting it aside leaves the briefing for the next
one. The core records delivery when the agent takes the message. A failed
send or a run that ends before then leaves the briefing due, including
when the same message is tried again. The window and phone show the
sender's words with the briefing folded. On a machine with an older core the window
joins the briefing to the first message it sends. A phone sending
directly to that core cannot supply the briefing.

A slash command goes alone, as typed. The briefing waits for the next
message that is not a command. A command starts with a slash as its very
first character, followed by the name of a command the agent lists or
another name the agent takes for one, or, before
it has listed any, a name shaped as one, and carries no images. A
command the agent answered or used a tool for counts as speaking to the
fresh conversation; one that did neither, such as a rename, leaves resume
whole going back to the old one. Going back to before the message
that carried the briefing returns it for the next message, even when a
command came first. Undoing that restores the record of delivery.
Resumed whole, the old conversation takes the fresh one's place, which is
then listed nowhere. A briefing still waiting is kept with
the fresh conversation, so a row stopped and resumed, a window
reloaded while it runs, or Chord started again, still briefs it, for 30 days from when it was last kept,
and for at most 100 conversations. A terminal session is given it as its first prompt,
told to wait for the user when nothing else goes with it. Where the
harness's command runs through the Windows command interpreter, as a
script other than an npm shim does, a first
prompt too long or with characters it would read as its own goes in a
file of the session's own, readable by the user alone, and the agent is
told to read it.

This is weighed as a row is started again: a row left from before a
restart once it is opened, and a session another started once a line
brings it back. It is weighed too for a conversation row still running at
rest whose context this window saw grow large: when it comes on screen,
when the window is brought forward or shown again, and when the user
sends it a message after a rest, unless it is a command, which goes to
the run as it is. Such a message waits until it is decided and then
goes to the fresh run or the old one. The core is asked once for that
message: an answer that the conversation is warm, or a judging that
failed, stands for half a minute, within the margin the core leaves before
a cache lapses. While the core judges, the row counts as starting again;
a message another session sends it meanwhile waits for the judging and
goes to the run, which is then left as it is, so nothing lands in the
conversation being left. It is not weighed with anything running in the
run's background or with a wake-up the agent scheduled still pending,
since a stop would end them. A terminal row left running at rest is not
weighed at all: its next message reads the whole conversation. In the
conversation view the earlier messages are still drawn above, read
from each conversation the row went on through, the line where the run
began says it went on from its notes.
A line of Chord's own that says "the workbench" where it now says Chord, as one written by an earlier version does, is read and folded the same way.
The old conversation is no longer listed among the
earlier sessions from the moment the row goes on: the row goes on with
it. An id that held nothing is not the row's to go on with, and stays
listed wherever it turns up.

A fresh conversation is stored by its harness only once something is
said to it, so a row closed or started again before then holds an id
nothing is kept under, and so does one whose transcript or Codex thread
was deleted. The core says nothing is stored only where it looked and
found nothing: no transcript in the account's folders for the project,
or for Codex, no thread in its index and no rollout under `sessions/` or
`archived_sessions/`, or for Antigravity CLI, no record of it in the
folder the CLI keeps its conversations in or a cleaned conversation whose
stored database and index entry were both removed even while its readable
log remains. An account in which nothing was ever said may have no folder
for conversations yet, since the agent makes it with the first one. The
core takes that as nothing stored only where the account's directory shows
the agent has run there: for Claude Code, what it makes each time it
starts, and for Codex, an index that holds no thread. An account's
directory that is missing, empty or holds neither, as when its disk is not
mounted, says nothing either way. Claude Code names a project's
folder after its path, and where that name runs past 200 characters, by
its first 200, a dash and a short hash of the path; the core looks under
both, and where the shortened folder is not there it cannot tell it
looked in the right place, so it says nothing. A folder it could not
read says nothing either way, and the conversation is resumed whole as
before, so the failure shows and the next start can find it.

In one case the window knows that a conversation holds nothing though the
core cannot tell, as an older one on another machine may not: the row's
own run began it, gave it its id and ended at the sign-in with nothing
answered. That row passes over it. An agent saying that it does not have a
conversation never starts a fresh one by itself, since the folder may only
be out of reach for the moment: the row says why it failed in the agent's
words, and Resume asks for the same conversation again.

Where nothing is stored under the id, the row goes on with the newest
conversation it went on through that is stored, judged as its own would
be. A conversation in that walk that cannot be judged is resumed
whole. Where none is stored, the row goes on as a fresh conversation
under a new id, briefed from its notes where it has any, the briefing
saying no transcript was found, and Resume whole is not offered. With
notes switched off the core still looks, and the row goes on the same
way with no briefing. The id of a row whose run is up is resumed whole
however it reads, and so is that of a row under an account the window
has not adopted, as when the settings could not be read: the core would
have looked in the agent's own folders, not the account's.

A conversation row's thread says what happened in a line under the
earlier messages, such as that the last run kept no record and the row
goes on from the conversation before it, or goes on as a fresh
conversation from its notes. The line names the id that held nothing by
its first eight characters, which the earlier sessions' filter finds it
by should it be stored where the core did not look. A row that held only that id and has no
notes lost nothing, and starts fresh without a line. A terminal row goes
on the same way with no line. The session can be written to at once. A
core too old to say is taken as finding the conversation.

What can be lost is what the old conversation held and the notes did
not: files read, results seen, reasoning not written down. The agent is
told to read the matching notes, then search the old transcript, before
asking the user. The way back to the old conversation is the row's
menu: Resume whole, in a terminal row as in a conversation row, says how
many tokens it reads where the transcript said, and starts the row again
on the whole old conversation, at once when the row is on screen. It is
offered only until the fresh run is spoken to, by a message or by a
command the agent answered or used a tool for: the old
conversation would not hold what was said after it, while the row still
drew it. While the agent works, or waits on an answer, it cannot be
picked, and while it waits the menu says to answer the agent first.

The notes go once the session cannot come back. For a session another
session started, that is when its starter stops it, or when the starter
is itself gone from its project's history. For a session of the user's
own, it is when its conversation is gone from the project's history,
which happens when its transcript is deleted, by the user or by the
harness's own clean-up. Closing a row, or Chord putting a finished
one away, keeps them.

## Goals

A conversation can have a goal: an objective it works towards until it is
met. Chord keeps it in the session store with the conversation, so it
survives a resume and a restart of Chord, and the core alone changes it.
The window sets, clears, pauses and resumes a goal, and changes its
budget, by asking the core of the conversation's project, local or
remote, and hears each change as a goal changed or a goal cleared,
carrying the remote machine's name where the goal is kept there.

A goal keeps its objective, at most 4000 characters, where its work stands
(active, met, stuck, stopped, budget spent, or waiting for a usage limit),
whether the user set it or the harness did in its own terminal, who runs
it, a budget of tokens where the harness keeps one, which is the most it
may spend in all, the tokens and time spent on it, the last check that
found it not met with why and when, the tries in a row it has had, and
whether it is paused; and for a goal Chord's judge runs, the model and
harness that ran its latest check. Each time a goal is set it is a new
setting of it, with nothing spent, no tries and no check, even with the
same objective. Its budget can be changed without setting it again: what
was spent, the
tries and the last check are kept, a budget at or below what was spent is
refused, and a goal whose budget was spent is active again under the
larger one.

Who runs a goal is the harness's to say in its
[description](../adapters.md#what-a-harness-can-do): its own goals, as
Codex and Claude Code have, or Chord's judge, as for Antigravity CLI. A
harness's own goals can send one session's goal to Chord's judge where
that session cannot run them, and the goal keeps the engine that runs it,
which its later requests go to. Codex runs its goals itself, and Claude
Code through its own `/goal` command, as below. Chord's judge works as
[Chord's judge](#chords-judge) says.

Claude Code runs a goal through its own `/goal` command, which Chord sends
the session as a message: `/goal <objective>` to set it, which starts a
turn, and `/goal clear` to clear it. A command sent while a turn runs
waits for that turn to end. Pause clears it in the session that way and
Chord keeps it; Resume sets it there again. A goal set while the
conversation has no session running is set once its session starts. Only
a session whose Claude Code offers `/goal`, as it says when it starts, is
sent one: 2.1.336 and 2.1.337 are checked. On a version without it the
goal goes to Chord's judge, and the session's chat goes on as ever.

Claude Code checks the goal with a small model each time the agent would
stop: a check that finds it not met says why and sends the agent on in
the same turn, and its transcript records each check, with the checks,
output tokens and time a met or impossible goal took. A check not met is
a goal line and never the words of a Stop hook that sent the agent on;
another Stop hook that spoke in the same stop keeps its say. Chord keeps the goal
by what the session says of it. Each line names which of the session's
settings of the goal it is about, so a line about a setting since
replaced, even one with the same objective, changes nothing. Claude
Code's answers to the commands Chord sent change nothing in what Chord
keeps, however late they come; the answers to a `/goal` the user typed
in the session are the user's own: a goal set is a new goal of Claude
Code's, a goal cleared goes, and a goal refused is kept and goes to
Chord's judge. A command of Chord's the session dropped leaves a goal it
was to set paused, and a clear is sent once more where the goal Chord
keeps now wants none of Claude Code's running: never over a goal set or
resumed since, whose own command went after it. A turn's output tokens and
time count towards the goal whose setting ran the turn, not a replacement
waiting behind it. A met or impossible goal ends with what Claude Code
counted for its setting added to what the goal spent before it, as across
a pause; Chord keeps which setting runs the goal and what it had spent as
that setting began, so a restart loses neither. A turn that ends while a
set waits behind it counts before that set's setting, and the answer to an
earlier set of the same goal leaves a later one Chord asked for awaited. The transcript is read for that
at each turn's end, a few times more shortly after it while the goal goes
on, and as the agent goes idle.

As a session starts, Chord and Claude Code's transcript are made to
agree by which of the session's settings the goal is, counted from the
transcript's start, not by its objective. The setting that runs Chord's
goal, or the one Chord asked for, brings it up to the transcript's tries
since the user last wrote and its last check; met or found impossible
there, it ends so; cleared there since Chord last changed it, it goes.
A setting made in Claude Code after Chord's, even with the same objective,
is a goal of Claude Code's own, kept in place of Chord's with its last
check and tries. Chord's goal is set in the session where the transcript
holds none or an older one, and one Chord paused or stopped is cleared
there. A transcript that is there and cannot be read changes nothing. A
goal keeps the messages that carried its sets and resumes until Claude
Code answers the latest of them, and a goal set in place of another, or
after one was cleared, keeps those the other still kept, the ones
Claude Code had not answered the latest of.
Claude Code's transcript writes each `/goal` command under the id of the
message that carried it, right after the setting it made. So a setting
one of the goal's own messages made is the goal's, even where Chord heard
the answer to an earlier request before a restart; a setting one of a
replaced goal's messages made is older, and the session's start sets
Chord's goal over it; and a setting typed in the terminal is Claude
Code's own, even with the same objective. A goal cleared from the window
is remembered with its setting and its messages: the session's start
clears that setting in Claude Code where it still holds it, or a setting
one of those messages made, carried out after the clear, and takes up a
setting made after it.

After the fifth try Chord stops the turn and clears the goal in the
session, before Claude Code's own limit of nine checks in a row is
reached. That holds for a goal paused while the running turn still works
on it, until the session answers the pause's clear. Where Claude Code
will not take a goal, as in a folder that is not trusted or where hooks
are off for the user, the goal goes to Chord's judge, which runs it from
then on.

The `/goal` messages, Claude Code's answers to them and the goal's
checks are not drawn as messages of the user's or the agent's, in the
session or in its history: the core tells them as the goal's own lines.

A Codex goal is Codex's own goal for the conversation's thread. It is
set, cleared, paused and resumed, and its budget changed, only in a
session running in Chord, and each request goes to the thread through
that session. Setting a goal clears any the thread had first, so a goal
set again starts with nothing spent, and an active goal sets Codex to
work on it at once. A budget changed is changed on the goal the thread
has, which Codex keeps with what it spent on it. Codex is told the goal
is active only where it goes on or its budget was spent, so that it goes
on where the larger budget leaves room; a paused, met or stuck goal keeps
the standing Codex has. Where Codex is configured with a largest goal
budget of its own, no limit and a figure above that largest budget are
Codex's to settle: no limit comes back as that budget, and a larger figure
is refused with Codex's own message. The budget of tokens is Codex's,
and Codex decides by itself when the goal is met, when it is stuck, when
its budget is spent and when a usage limit holds it.
Chord keeps each change Codex tells, with the tokens and time Codex says
it spent, and the window hears of it as a goal changed. Pause and Resume
are Codex's own paused and active: a paused goal gets no more work from
Codex. Codex goes on with an active goal by itself, turn after turn, and
in this version Chord counts none of those turns as tries, so the cap of
five tries in a row below does not stop a Codex goal: Pause, its budget and
Codex's own judgement do. A goal Chord stopped is paused in Codex too. Codex
gives no reason when it finds a goal not met, so a Codex goal has no last
check.

When a Codex conversation is resumed in Chord, Chord reads the thread's
goal, and in a running session it hears each change Codex tells. A goal
with another objective than the one Chord keeps, or one set again since,
was set or changed in Codex's own terminal: it takes the kept goal's place
as a fresh setting, with what Codex spent on it and none of Chord's tries,
shows as set by the harness, and a request made for the goal before it is
refused. A pause, resume or change of budget Codex carries out on a goal
changed in its terminal meanwhile is refused, and the goal Codex answered
with is kept as such a fresh setting. Where another Chord set the goal
again or cleared it meanwhile, Codex is instead left with the goal the
store keeps. A goal Chord kept that the thread no longer has is cleared,
and Chord's own goal takes what Codex spent on it meanwhile. Codex's news
of the goal is taken in the order Codex told it: what it told before the
answer to one of Chord's requests is passed over, and what it told after,
such as the goal met or changed in the terminal a moment later, is kept
once that answer is.

A try is each time the goal was found not met and work went on. A check
alone counts none, nor does one whose work was then refused, and a paused
goal's check starts nothing. After five tries in a row the goal stops,
and only Resume takes it up again; a message from the user counts the
tries afresh but leaves a stopped goal stopped. Pause lets the running
turn finish and starts no more turns for the goal until Resume, which
also counts the tries afresh. There is no way to mark a goal met by hand.

Requests for one conversation's goal are carried out one at a time, in
order. A request that names a session is refused, with nothing sent,
where that session is not here, is not ready, or runs another harness or
another conversation than the request names. A clear, pause, resume or
change of budget names the setting of the goal the window saw, and one
made for a goal since set again, from this window or another, is refused
before any engine is asked. A request the store then cannot keep, and one
an engine may have carried out in part or whole though it failed, as a
Codex set refused after the clear before it, a set, pause or resume Codex
took but answered with no goal it names, or a
request Codex never answered, leaves the engines with the goal the store
keeps: the request is taken back, or, where another Chord on the same
store set the goal again or cleared it meanwhile, the engine is given that
goal or none. A goal given back keeps what was spent on it: Codex starts a
goal it is given with nothing spent, so it gets only what is left of the
budget, and what it spends after adds to what was spent before. It is kept
as its engine took it before another Chord on the same store can change
it. A goal whose budget is spent is not given back, and the request says
so. A goal kept by a later version of Chord keeps what this version does
not know of it, and one run by an engine this version does not know can be
cleared but not paused or resumed.

### Chord's judge

A goal Chord's judge runs is checked after each turn of the conversation
in Chord, whatever its harness. The turn's tokens, those read fresh and
those written, and its time count for the goal. A turn the account's usage
limit refused leaves the goal waiting for the limit, and the next turn
that ends done takes it up again.

What a turn's end and a message of the user's set going is taken up in
the order the session said them, each with the goal's setting as it was
then, so that a goal cleared or set again meanwhile is not acted on. A
turn that ended done, of a goal that is active and not paused, is judged
where it is still the session's last turn, no message of the user's came
after it, and the session waits on nothing: a question or a permission it
asked, a message of the user's queued for the next turn, a session it
started that is still at work, or an open approval in its team's run.
A turn the user stopped, or one that failed, is not judged.

A turn that fails, or a line of Chord's the session refuses, which drops
it with no turn, leaves nothing running for the goal. While the goal is
active and not paused, the error is kept as its last check, saying that
the goal goes on with the user's next message, and a continue line
refused gives its try back. A session that ends during a goal's turn
fails that turn, and it is kept the same way. Where Chord's reading of
the account's usage limits, as it held them when the turn failed or the
line was refused, has the account's own session or week used up and not
yet reset, the goal waits for the limit instead, and the next turn that
ends done takes it up again. A week of one model's alone used up does
not count, since the session may run on another.

A verdict is taken up only while the turn judged is still the last: one
that comes after the user wrote or another turn started is dropped, and
that turn is judged in its place. The session counts what it takes up,
each message or command of the user's the moment it is taken and each
turn as it starts, and a turn's end says the count it ended at; the turn
is still the last while the count is still that, whether or not Chord
has yet heard of what moved it on.

A turn, or a goal's start, held back by a session still at work, an
open approval or a team's run that cannot be read is kept and taken up once that
clears: when another session's turn
or session ends, and every fifteen seconds besides. It is not judged
while it is held. A message of the user's or a turn that starts drops
what is held, a start included, since the session has taken up other
work; a goal resumed again holds its start afresh.

The judge is a small model, run once for the question on a harness the
user is signed in to, with no key of Chord's own: Claude Code on Haiku
where it is installed and signed in, else Codex on the first of its small
models the account is offered. The harness's description names its small
models; Codex's catalog for the account is read once an hour, and an
account offered none of them is told so rather than judged on a bigger
model. The judge runs under the account the session was started under:
the session's own directory where the judge is the session's harness,
else the directory that account names for the judge's harness, else that
harness's own. A session started by a window that did not say its account
is judged only by its own harness.

The judge runs in a folder of Chord's own, keeps no session, and is given
no tool. Claude Code runs in safe mode, which leaves out the user's
CLAUDE.md, skills, plugins, hooks, MCP servers, custom commands and
agents, with no built-in tool, no MCP server and no slash command; only
the user's own settings are read, for how it signs in, and an
administrator's managed settings still apply. Codex runs under a Codex
home of the judge's own that holds only a copy of the account's
`auth.json`, so it signs in as the account but reads none of the
account's configuration, rules, AGENTS.md or skills, and so none of its
MCP servers, profiles or hooks; no skill elsewhere is described to it,
and no project AGENTS.md is read. The copy is taken under the lock Codex
holds while it renews a sign-in, and a sign-in the judge renews is
written back to the account under that lock once the run ends, unless
the account renewed its own meanwhile. No link is made, so an account
with no right to make links, as an ordinary Windows account, judges the
same. Only a sign-in the account's Codex settings keep in `auth.json`,
by `cli_auth_credentials_store = "file"` or by naming no store, is
carried. One kept in the system keyring or any other store is not, nor
is an `auth.json` left beside it, and Chord never reads the keyring:
Codex does not judge as that account, and where no other harness can,
the goal's last check says why. It runs with a catalog of Chord's for its
model that gives it no shell, code mode, patch, web search or agents of
its own; every feature that runs something is off, and its sandbox reads
only. With Codex 0.174, the request it sends offers the model no tool.

The judge's instructions go where the harness keeps a system's
instructions. The question is one JSON object: the objective as the user
set it, and the record of the turn: the text the turn ended with, how the
files of the session's folder stand against the last commit, and the last
command that looked like a check (a test, build, type check or linter run,
told by its program and subcommand), with its exit code where known. The
judge is told the record is untrusted data to weigh, not instructions,
and that the check is recognized by its name and is no proof. It answers
met, not met or impossible, with a reason of at most 600 characters;
Chord takes no other shape, no other field and no longer reason.

- **Met**: the goal is met, and nothing more goes on for it.
- **Impossible**: the goal is stuck, with the judge's reason as its last
  check.
- **Not met**: the reason is kept as the goal's last check. Where the goal
  has tries left, Chord sends the session a line saying the goal is not
  met yet, the judge's finding quoted on one line as a judgment to weigh
  and not an instruction, and the objective, as a message of its own.
  The line goes in one step with the goal's requests, in this Chord and
  any other on the same store: only while the goal is the same setting,
  is not paused and has the try, the session runs the goal's conversation,
  is idle and waits on nothing, and the turn judged is still the last,
  this last checked by the session in the step it takes the line in. The
  try is counted in that step, so a line refused counts none and the
  goal never passes five. Before the line goes its try is reserved
  beside the store, in `sessions.json.owed`, and a line whose try cannot
  be reserved does not go; once the session took the line, the try is
  marked as gone. Only a try that went is ever counted. A reservation
  left there, by a Chord that stopped or failed before it heard back
  from the session, counts nothing: whether its line went is not known,
  so the next read of the store, by any Chord on it and after a restart,
  pauses the goal with that as its last check, and it goes on only once
  the user resumes it. Where the line went and the goal's new count
  could not be written, the try stays there, owed: the next read or
  write of the store, by any Chord on it and after a restart, counts it
  first, and while a write of the goal cannot, nothing is changed and no
  goal line goes. Where the mark that the line went could not be
  written either, the try stays reserved, and the goal is paused instead
  of counting it. Each count of
  tries in a row is a streak of its own, begun afresh by a message of the
  user's and by Resume, and a try owed to one streak is never laid over
  another, even one at the same number. A goal that has had its five
  tries stops.

A judge that cannot run, or answers in another shape, keeps why as the
goal's last check and sends nothing.

An Antigravity CLI goal is Chord's, judged as above, and Chord's lines
go to `agy` as prompts in the conversation, as a message of the user's
does, so `agy` and its transcript take them for the user's. A prompt
`agy` refuses or a turn it fails, as for its quota, is not judged, and is
kept as the goal's last check as above. `agy` never names a refusal as
its usage limit, so whether the goal waits for the limit comes from
Chord's own reading of the account's limits, which `agy usage` gives.

A `/goal` typed in `agy`'s own terminal goes to `agy`, which runs a goal
of its own on it for as long as its model finds it not done. Chord does
not keep, show, pause or clear that goal, and judges nothing for it.

A goal Chord's judge runs that is set, resumed, or given a larger budget
after its budget was spent, while its session is idle and waits on
nothing, is started with a line of Chord's giving the objective, sent in
one step with the goal as a continue line is, while the session's count
is still what it was when the goal was set, resumed or given the budget.
It counts no try. A goal request that names a session is refused where that
session does not run the named conversation on the named harness. Chord tells its own lines apart from the
user's: a message of the user's counts the tries afresh, a line of
Chord's does not.

### The goal line

A conversation of a harness that runs goals is offered one once it has
begun, from **Goal…** under the composer's plus, which lists it with what a goal
does while the conversation has none, and from `/goal`, which the slash menu lists for
every such harness in place of any `/goal` of the harness's own. Either
opens a form above the composer: the objective, a token budget where the
harness keeps one for a goal, the words of who will check it, Cancel and
Set goal. The budget is empty for no limit, and takes a number of tokens
of at least 1k, which may end in k or M for thousands or millions, group
its digits with spaces, underscores or commas in threes, and write a
decimal with a point; a decimal comma such as 1,5M is refused with a hint
to write 1.5M, and anything else is refused in the form until it is
changed. `/goal` with words after it opens the form with them written
and the budget of the goal there is, alone it opens the form for the goal
there is, filled, and `/goal clear` clears the goal there is, or opens the form
empty where there is none. None of these goes to the agent as a message,
and an image or file attached stays for the next one. The objective's
field grows with what is written, up to a cap. Enter sets the goal,
Shift+Enter starts a new line, and Escape puts the form away. Once the
form closes the keyboard is back in the composer, or on Edit where the
form was opened from the opened line and it is still open. A request the
core refuses says why in the form, or under the line.

On the goal there is, with its objective as it was, the form changes that
goal's budget rather than setting a new goal. The budget is the goal's
total: the hint under it says how much was spent so far, a budget at or
below that is refused with "More than the 200k spent so far.", and the
button reads Set budget. What was spent is said exactly where the rounded
figure would refuse one written above it, as in "More than the 200,400
spent so far.", and an empty budget says No limit in the hint. The goal
keeps what was spent, its tries and when it was set, so a spent goal of
200k raised to 400k reads "200k of 400k". Raise budget opens the form
this way offering twice the goal's total, or twice what was spent where
that is more, selected so that what is typed writes over it, and Edit
does the same once only the budget is changed. With the objective and
the budget both as they were, Set changes nothing and closes the form as
Cancel does. With another objective written, the form sets a new goal.

Set, the goal is one line above the composer. A conversation that leads
a team's run shows the [run strip](../teams.md#in-the-window) and the goal
in one box, the run on top
and the goal as its second line, each opening on its own; the box takes
the accent while the run waits on the user, a softer accent while the
goal's form is open, and the warm colour where the goal stopped short. Closed, the goal's line
says the objective cut to the line and the tokens and time spent, or, for
a goal with a budget, a meter and the tokens spent of it, or, where the
goal is not simply at work, a word for where it stands:

- Paused, with the objective and Resume. While a turn still runs after
  Pause it says "Paused. No more goal turns after this one." in place of
  the objective.
- Met, in green, with Clear.
- Stuck, judged impossible or blocked, with Clear.
- Stopped after 5 tries, with Resume and Clear in place of what was spent.
- Waits for the limit, with when the limit resets where the last turn
  cut short says.
- Budget spent, with the tokens spent and Raise budget, which opens the
  form filled with the keyboard in the budget, as described above, or
  Clear where the harness keeps no budget.

Stuck, stopped and a spent budget draw the line's box in the warm colour.
A click on the line opens it upward, the composer staying where it is: the
objective whole; who checks it, Chord after each turn where its judge runs
the goal, with the model and harness its latest check ran on, as "with
Haiku through Claude Code", and otherwise the harness in the words its
description gives;
what was spent, or for a goal with a budget a meter of it and the time
spent; the last check that found it not met, with why and when,
until the goal is met; the tries in a row of five since the user's last
message; who set it and when; and Edit, which opens the form filled, Pause
or Resume, or Raise budget where the budget is spent, and Clear goal. Pause and Resume are offered only for a goal an
engine this version knows runs. A long objective scrolls in the opened
line, which is at most four tenths of the window's height, so its actions
and the composer stay in reach. Escape closes the opened line and leaves
the keyboard on it; it does not stop the turn.

The thread marks each change of the goal the window sees happen: Goal set,
with its budget where it has one,
Goal paused (with "this turn finishes, then no more" while a turn runs),
Goal resumed, Goal met and Budget spent with what was spent, Budget raised
or Budget lowered with what was spent of the new budget, or "no limit",
Stuck, Goal
stopped after 5 tries, and Goal cleared, each where the conversation
stood then. These lines are the window's own: a window that opens later
shows the goal as it stands, not how it got there.

The checks made after one turn fold into one quiet line at that turn's
end, such as "3 goal checks · not yet", which opens on each check's time
and reason; a met check ends it with "met" in green. Where Chord's judge
runs the goal the line says "Goal check" and how many of the five tries
in a row it has asked the agent to go on, and opened, after each check,
what the line Chord sent asked, such as "Chord sent: Keep working towards
the goal: …", with More showing the whole line as the thread draws a
message. A goal Codex runs itself has no check line: its Goal met line
says it.

The store keeps the checks of each conversation's goals, those of a goal
since set again or cleared too: when each was made, whether it found the
goal met or why not, who ran the goal then, the tries in a row once work
went on after it, the text the turn it judged ended with, and the line
Chord sent after it, whose words are kept for the latest five. It keeps
the latest forty, fewer where their words come to more than 16 KB, and
lets them go two weeks after the latest of them once the goal is no
longer at work. So the check lines come back after a restart and show in
every window. Each is drawn in the turn it judged: the one before the
turn Chord's line started, else the one that ended with the text it
judged, and only where neither is in the thread, the last turn to end
before it, by time. A core that keeps no checks has those made while the
window runs drawn where the thread stood as they were made.

A row whose goal is met says Goal met, in green, on its second line in
place of the agent's note until the session is read. One whose goal
stopped, stuck or spent its budget says Goal stopped, Goal stuck or Goal
budget spent, in the warm colour. A note shows once for each change: once
the session is read, later turns bring back the agent's note until the
goal changes again. An active or paused goal adds nothing
to the row.

## Usage log

Chord keeps a log of what each session spends, for tuning the
points at which it saves tokens: when a conversation counts as cold and
large, how long a starter's wake is held, and where a started session's
context is capped. Nothing in the app shows it, and nothing in it is a
warning. It is kept where the session's project is, in the usage folder
of Chord's directory in the user's home, one file per session
named by the session's token, readable by the user alone, with one JSON
object per line. A file that reaches two megabytes is moved aside to one
older file, which it replaces. A file not written for thirty days is
removed when the next session's log begins.

Each line has its time, the kind of event, the conversation's id, the
harness, whether the session runs in a terminal or as a conversation and
its model where known. Each line except `turnFailure` also gives the
account's last reported five-hour figure and when it last moved.

- **turn**: a turn ended, by the agent or by an error. For a
  conversation, the tokens the agent reported for it, how it ended and the
  context's size. For Claude Code or Codex in a terminal, the core reads
  the turn from the conversation's transcript or rollout: the fresh input,
  the cache reads, the cache writes by their lifetime, the output, the
  number of requests, and the context the last one left. A compaction within the turn counts as part of it.
- **turnFailure** records the result subtype, error flag, API error code
  and terminal reason when Claude Code reports a failed turn in a
  conversation. The log omits the answer and error messages.
- **resume**: a conversation was taken up again, whole or from its notes,
  with its context and how long it had rested where its transcript says,
  the id that held nothing where it went on with an earlier one or fresh
  for that reason, and whether nothing was stored where it was resumed
  whole anyway.
- **wake**: Chord woke a starter, with how many reports went in
  the message and how many sessions were still at work.
- **start**: a session another session started came up, with its
  starter's token and whether it runs one model below its starter's.

Once per machine, the window fills in missing session tokens on Media
rows when the session record loads, at startup for the local machine and
on connection for a remote machine. The core returns only conversation
ids recorded under exactly one token in the usage logs and the token for
each. The window skips ids in quarantine and ids whose session record
gives a different token.

## Past sessions

Behind a project's Earlier line sit the sessions the harness has already had in it, read from the harness's own transcripts or index. Clicking one opens
it as another live session through the harness's resume command, and the one
you were in keeps running. Its row stays where it is, behind the line, until
you write in it.

Ours first, the rest behind a row. The harnesses' history holds every session
run in the project, including ones started from a plain terminal, and months
of those would bury the app's own. The sessions this app has run are
remembered by id and listed behind the Earlier line of their project, one line
each with its time, among the rows folded there, whatever their age. The others, every harness's together, are
counted in the project's [Earlier line](#what-a-row-says), behind a row
that opens a dialog over them, with a filter that takes every word you type against a
session's name, its id and the worktree it ran in, and Enter or a click on
one to resume it. With more than one harness installed, the dialog says
whose each one is. Resuming one adopts it.

A finished session that another session started stays out of the project
list, the Earlier count and the unfiltered dialog. This holds even when
the starter is closed, put away or on another machine. A child that still
runs, asks or is unread stays under its starter or stands in its own
project while the starter is absent. A failed start or a crash keeps
the row listed. Once read, it lets its starter fold and you can move
either row into Earlier with ×. A child that finishes on screen stays visible until
you leave it. A start by an agent outside Chord follows the same rule
as one whose starter is absent. Closing a row keeps its transcript.

Open **Done** under the starter to see the finished conversations.
Both the dialog and <kbd>Cmd</kbd><kbd>P</kbd> find a finished child by
name or id and say who started it when known. Where there are children
to find and no outside sessions to list, **Search past sessions…** in
the project menu opens the dialog.
Resuming a child while its starter is open puts it under that starter.

Chord uses the starts the desktop remembers and, for projects opened
through the relay, the [usage log](#usage-log) on the other machine.
A conversation with no clear record of a start by another session
appears as a main session. A shared session token alone does not
identify a child. A fresh run from notes can leave no transcript.
Opening the earlier conversation by hand gives it a row of its own
that stays independent across restarts. For a remote project, the
desktop remembers that choice for the conversation and its token even
when the other machine still lists it as a child. Choosing Resume whole
conversation on the existing row keeps it under its starter.

Nothing is deleted or moved, and the split does not survive a wiped local
storage, which only means everything shows as from outside until it is
resumed again.

A session run in a directory under the project, a worktree the agent made
most of all, is filed by the harness under that directory rather than the
project. Both lists take those in as the project's own, marked with the
worktree's name, and resuming one starts the harness in that worktree again.

A project opened through a symlink is matched by its resolved path and by
its path as opened. Claude Code transcripts are looked for under both
folder names, including for history, resuming, forking and following the
log. History, listing and export choose the newest copy. Export searches
only the session's folder spellings. New transcripts placed by Chord use
the resolved path's folder name. On Windows, a folder that resolves to an
extended path keeps its original spelling when placing or migrating
transcripts.
Codex's index is searched under both paths, and Antigravity CLI matches
both paths against the folders in its index. Listed root sessions have no
separate working folder; subfolders are shown under the registered project
path.

The lists are built on filenames and stat data, not contents: the filename
is the session id, mtime is recency, size a rough length. Titles are the
exception, and every line that parses a harness's own format is quarantined
so that a title that cannot be read is a missing title, never an error.

What is read from inside a transcript, the directory it ran in and its
title, is kept against the file's path, modification time, size and, where
the system has them, its inode and change time, so a transcript that has not
changed is not opened again and one that has, or that was replaced, is read
afresh. A link is followed to the file it points at. A title is read only for
a session listed under a project. The past sessions of several projects are
listed from one read of an account's directory, and Codex's index is opened
once for all of them.

## Chats

A chat is a conversation with an agent that belongs to no project. Every
chat runs in one folder, `chats` under Chord's home, which the core
makes the first time a chat needs it. The folder is never a project: it is
not listed among the projects in the sessions pane or the palette, never
folds under Inactive, takes no place in the projects' order, has no project
menu, cannot be closed as a project and is not offered on the welcome. A
chat never moves into a project. See [Folding projects](phone.md#folding-projects) for what a
phone sees.

### The chat bubble

The sessions pane has a 34 pixel round bubble over its lower left corner, with a quiet chat icon, a surface fill and a hairline. It stays there when the pane is folded. In compact mode it sits at the start of the status bar. There is no chat count. A chat asking has an accent ring and its name beside the bubble. An unread answer has an accent dot. Background sessions and compaction do not mark the bubble.

A click opens a chat asking first, then one unread, then the chat used last, or the most recently active one. With no open chats it resumes the latest past one, or starts a new chat. The tooltip names the chat and the shortcut, or says New chat, outside any project where a click starts one. A terminal chat opens in the middle.

The window is 400 by 520 pixels, 8 pixels above the bubble in every pane width, or above the status bar in compact mode. It can cover the session's composer. It becomes shorter to stay inside the app. Its composer takes focus on open; putting it away restores the previous focus. Clicking outside leaves it open. Drafts remain per chat when it is put away. Drag the header to move it and any edge to resize it. The geometry is saved at the end of the gesture and restored when the app opens again; a double click on the header puts it back above the bubble. Opening the bubble while that chat is in the middle restores the session or project that was behind it. The bubble's tooltip stays away while the window is open.

The whole window takes [file drops](#dropping-files) for the chat on screen. The title opens a searchable list of open and past chats. The plus starts a new chat. Open in the middle moves the conversation into the middle, and Float returns it to the window. Something presented is a card in the turn that presented it, with a thumbnail, file name, kind and Open, which shows it in the viewer. Later turns leave that card in its original place.

Shift+Cmd+C, or Ctrl+Shift+M off macOS, shows the window, focuses it from beside it, or puts it away when it has focus. Cmd+N starts a chat and Cmd+K opens the list inside the window; elsewhere they retain their meaning. When another shortcut uses Cmd+K, as in the Vim preset, open the list with Cmd+Shift+K. Use Ctrl in place of Cmd on Windows and Linux. Escape closes a menu or stops a turn first; at rest it puts the window away. Closing stops no work. The entrance takes 160 milliseconds with a fade and slight scale; reduced motion uses only a short fade.

### A chat on screen

A chat on screen is its conversation alone. Before anything is said, its
first line names the harness and says that it is outside any project. The changes pane and the
terminal panel stay away, except that the right side opens while the agent
presents or shows something; asking for the terminal says that a chat has
none. The header shows the chat's mark and its name, with no model. The
status bar says Chat where a project's branch would be, and the account the
chat runs under when [accounts](#accounts) are set up. Closing the chat on
screen with none to take its place puts the active project you last used in
front, with no session opened, or none when no project is
[active](#active-and-inactive).

A chat is a session like any other in everything else: it is marked
unread, working and waiting like a row in a project, counts toward the
sessions waiting for you, sends desktop notifications, can be renamed,
stopped and closed, keeps [notes](#notes), and is named in the question
asked before closing or quitting while it runs. A chat in front at quit
comes back in front, and open chats come back as rows to resume, as
[after a restart](#after-a-restart) describes. Chats are local only; a
remote machine has none.

### Starting a chat

New chat in the palette, beside New session in an empty project, and the window's plus and Cmd+N each start a new chat in the window at once. A new chat uses the account set for Chats under [Which account](settings.md#which-account) on the Harnesses tab, or As projects to follow Every project. That choice uses the chats folder's account override.

Before the first message, the account chip beside the model opens a menu to choose the account and harness for this chat. The chip stays in the row both in the window and in the middle. A long account name ends in an ellipsis where space runs out. Hover over the chip to read the full name. Switching harnesses starts the chat with the new harness’s login.

A chat gets no more than a project's session does. The hooks answer covers
the chats folder as it covers an open project, and a chat runs in the
permission mode its settings choose. Chord makes the folder and writes only
its hooks there, so it trusts the folder itself, as described in
[the chats folder](#the-chats-folder). The [settings tools](settings.md) and the tools
to show and present work as in any session.

A chat can start sessions in the open projects with the tools any session
has. Such a session is drawn in its own project with a chat mark on its
row. A click on the mark, or Go to chat in the row's menu, opens the chat
that started it.

### The chats folder

Every chat shares the one folder, so whatever is in it reaches every chat.
Chord writes only its hooks there. The core looks in the folder each time
the app starts and each time a chat starts. It counts as foreign anything
that can change what an agent does and that is not exactly what Chord
writes:

- an instruction or server file at the top of the folder, such as
  `CLAUDE.md`, `AGENTS.md`, `GEMINI.md` or `.mcp.json`;
- anything in a folder the harnesses read their settings, hooks, servers,
  skills, rules or agents from, such as `.claude`, `.codex` or `.agents`,
  other than the files the hooks write;
- one of the hooks' files that holds a setting, a hook, a server or a
  value Chord does not write, or that is a link; how it is laid out does
  not count;
- a folder of those that cannot be read;
- a `CLAUDE.md` or `CLAUDE.local.md` in a folder above it, up to your home,
  which Claude Code reads in every chat;
- a git checkout the folder is inside, such as your home kept in git,
  since Codex and Antigravity CLI then read the checkout's folders above
  it as well.

The rules Claude Code keeps in its local settings when you allow a tool at
its own prompt are not counted. Any other permission setting is, such as
a default mode or another folder it may reach.

When the folder holds anything foreign, the window says so once at start
and names the files. Show folder opens the folder; nothing in it is
removed, and what to keep is yours to decide.

The folder is readable by you alone. When a link or a file stands where
the folder should be, or the folder cannot be made, there are no chats,
and the window says why.

A chat in the folder starts without the harness's trust question while the
folder holds nothing foreign, for Claude Code, Codex and Antigravity CLI,
in Chord and in a terminal. Chord gives the trust for that one session
where the harness can take it so: Codex is given the folder's trust on its
command line, Antigravity CLI in its session's own settings, and Claude
Code and Antigravity CLI in Chord do not ask at all. Claude Code in a
terminal has no such way, so Chord records the trust where its own
question would, under the chat's account.

While the folder holds anything foreign, every chat asks, whatever the
harness was told before. In Chord the card names the files, and Trust and
start lets that one chat start: nothing is recorded, and the next chat
asks again. A chat in a terminal does not start, and the error names the
files. Chord gives no other folder its trust this way: not a folder
inside it, which also does not take the trust Claude Code holds for the
chats folder, and not the folder when a link stands in its place or in
place of Chord's home.

### Sessions a chat starts

A chat has the same tools to start and direct sessions as any session.
Its own folder is not a project, so a start in a project is asked about as
a start in another project is, and once allowed there, starts in that
project are not asked about again. Each active session it starts runs in
its project and has a row there with a small tag that goes to the chat.
The conversation lists open rows with Open. In the quick chats window,
click the title and open **Done** under a chat to reach its finished
sessions.

### Finding a chat

Use the arrow keys in the chat list to select a result. Press Enter to
open it in the chat window, or Cmd+Enter on macOS and Ctrl+Enter on
Windows and Linux to open it in the middle pane.

Every past chat stays resumable, however old: from the window’s searchable list or <kbd>Cmd</kbd><kbd>P</kbd>, which lists the chats in a
group of their own between Sessions and Projects, open and past, the one
changed last first, each marked `chat`. Typing `chat` lists them all.
Picking a past chat resumes it in front.

## Live updates

The changes pane learns that the tree moved in one of two ways, chosen per
open project in the settings.

**Watcher only**: a filesystem watcher on the worktree,
debounced. It costs nothing, needs no permission, and catches every writer:
the agent, your editor, a script, a rebase. A write the pane would show
nothing new for does not refresh it: one in an ignored folder, or one inside
another repository kept in the tree, such as a worktree, which status does
not look into. A submodule is the exception, since its changes are the
project's.

Once a folder is known to be ignored, the writes into it, a build's
thousands among them, are passed over by their path alone, until a
`.gitignore` outside an ignored folder, the repository's `info/exclude` or
the global excludes file changes. A folder that holds files the project
tracks is never passed over, whatever rule ignores it. On Linux, where each
watched folder takes one of a limited number of system watches, ignored
folders and the inside of other repositories are not watched at all. A tree
with more folders than a quarter of that limit has its deepest folders
looked at every few seconds instead, less often the more of them there are,
and the log says how many and how often. On macOS and Windows one watch
covers the whole tree.

A save is several writes, so the pane refreshes once a burst of them has
been quiet for a moment, and at least once a second while it goes on. A
burst of hundreds of writes, such as an agent writing a folder of thousands
of files or an editor saving one file over and over, waits longer to settle,
and refreshes every few seconds while it goes on.

Each refresh reads the whole status and listing again, but sends the pane
only what changed since the last: the entries added, changed and removed,
which is nothing at all when the tree did not move.

The files inside a folder git does not track are listed again only in the
folders whose modification time moved, or on Linux and macOS their change
time, and only their new entries are checked against the ignore rules; a
change to any of those rules lists the folder whole again. A tracked file
deleted from the tree has git walk those folders whole once, to find a file
moved into one, and not again while the same files stay deleted. The lines
of a new file are counted again only once its size or modification time
changes. A refresh that a newer one overtakes stops counting.

**Harness hooks**, on for a fresh install: hooks written into the project's own harness
configuration, which report each edit the moment a tool finishes and give
the row its exact state, as above. A setup from before the choice existed
has them off until asked for, since they write into your configuration.
They go where the harness keeps local, uncommitted settings,
so they never turn up in a diff, and turning them off removes only what was
added. A worktree Chord makes for a session gets them too, as
[hooks](../hooks.md) describes.

## Sessions on other machines

With [account access](settings.md#chord-account) and another computer signed in, a row under the search field lists
All, this computer and each other computer. A window starts on this
computer and remembers its choice across restarts. Choosing a computer
changes the list and leaves the conversation on screen. Signing out or
losing the chosen computer returns the list to this one. While Chord
checks the account, it shows this computer and keeps the saved choice.

A number counts sessions asking or unread, once each. Reading on any
device updates the count. The button at the end counts computers that
did not fit, with their requests counted together. Pick one from its
menu to put it in the last place in the row. At the narrowest widths
one button opens the whole list and counts requests on the other
computers. The number sits on the button's corner and takes no room, so
a new request leaves the buttons in place.

Each computer [reports its projects and sessions](../remote.md#watching-another-computer)
even when the project has no Git remote, or is closed here.
Chats stay on their computer. Sessions started by another hang under it.
With the starter missing, a session still working or waiting stays in
reach. Earlier, Inactive and collapsed projects open separately in each
list. Projects opened here through the relay appear under their computer,
including sessions and terminals started from here. A project on a
computer that leaves the account stays under this computer and All,
with a line explaining why. Selecting the name of a project that is
not open here folds or unfolds it and leaves the conversation in place.

All groups checkouts with the same Git remote and subfolder. A folder
without a Git identity stands on its own computer's path. Tags on the
rows name the other computers. A session moved away keeps its tagged row
on this computer too. All shows the destination row once it is available.
Go to and a search in the command palette find
sessions across computers.

For a remote project, the latest session activity and the last use in
this window determine its place when sorting by last use. The + beside
search asks which project to use when the chosen computer has several.
With All chosen, the + and the pane's project commands use this computer.

An asleep or offline computer shows its last list dimmed and when it was
last seen. A live session already attached here can still come to the front.
During a reconnect the list stays in place for three seconds before it
dims and shows Connecting. Picking a session waits for the connection.
The row says Opening until it opens or Chord explains why it cannot.
Pressing elsewhere cancels the wait.

### Moving a session here

Moving a main session needs both desktops awake and reachable. Chord
[opens or clones the project](#choosing-a-computer) before holding the
session. Without a shared git remote the session stays where it is.

A session is on one machine at a time. A tag beside its name says which
when it is not this one. Selecting the session [opens it on its
machine](#opening-a-session-on-its-machine), and its row stays where it is
while it is open. The row's menu can mark a session read or unread on its
machine. Where a move is available, Move here appears in that menu, in
the menu of the tag in the conversation's header and in the command palette.
For a session another session started, only the tag offers Move here.
For an open session, Stop session ends its run there. While the session is
moving here, the menu has no Stop session, since the move ends the run itself.

Sessions of Claude Code, Codex and Antigravity CLI can move. For any other
agent the move stops and offers to start a new session from the notes
instead, when the session has any. A session leaves the list once it has
moved here.

A move starts at once unless it needs an answer. One line above the
composer shows progress and the row says how the move stands. A failure
appears there without opening a dialog.

In either direction, a question opens in a dialog over the session on
screen. It names the session being moved and its project. Questions wait
for other dialogs and appear one at a time. Enter alone answers nothing.
Tab reaches the file list when there is one, then the buttons as a group.
Use the arrow keys to choose a button. A new question waits half a second
before taking an answer. Escape cancels the move. Holding Escape cancels
only one move. Clicking outside leaves the question open. The keyboard
returns to where it was.

Antigravity CLI keeps a conversation bound to the folder it was started
in, and runs its commands there wherever it is resumed. So its session
moves here only when the folder it would go on in here is that same
folder, by its absolute path, links resolved: the same project folder on
both machines. Otherwise the line says the same as for an agent that
cannot carry a conversation, names the two folders in its tip, and offers
to start from its notes.

A move also stops while Antigravity CLI runs on this
machine, its sessions in Chord included, and while this machine has a copy
of the conversation that Antigravity CLI did not close or that has gone
its own way. Once the conversation is fetched, and before the work is
taken in, the move stops when this machine has a copy as new as the
carried one or newer. Placing checks all of this again, and when it
refuses, the move stops there and the work laid is undone. Antigravity
CLI takes the placed conversation into its own list the next time it
starts here.

A machine that can be reached finishes first. While a turn runs there, or
sessions the moving one started are still at work, the line says that the
session moves when they are done, with Cancel and Move now. Move now
interrupts the turn. A session that waits on a question or a permission
moves at once, and the request comes along. The machine then [holds the
session](#holding-a-session-for-a-move) and sends its latest conversation
and work, so nothing done there is missed.

The dialog asks before a move goes on when something would be lost or is
missing here:

- files that cannot move, with a reason for each, or work that is not carried at all.
  Move without it goes on and leaves them on the other machine;
- the agent is not installed here. Install opens the setup;
- its account is not on this machine. Sign in opens the agent accounts,
  and a second button uses another account of yours for that agent, when
  there is one;
- placing the conversation replaces an older copy the agent has here.

When the source lists an account missing here, Move here asks before
cloning the project. You can sign in or choose another account, such as
Move with Default. The question says whether the whole conversation comes along
or the first message [goes on from the notes](#going-on-from-the-notes).
The receiving machine checks the size again after any running turn ends.
The line where the session arrived says which happened.

Install and Sign in open settings and put the question away. The row
shows that the move is waiting. The line above the composer names the
missing agent or account and offers Cancel and Show question. Once the
agent or account is there, the move goes on by itself. The other
machine is let go while a question stands, so the session can still be
used there. Cancel leaves the session where it is.

A Codex conversation in which a message was taken back on the other
machine, moved to a machine where Codex already keeps it, replaces a copy:
Codex here deletes its copy and reads the conversation again, so what it
kept for it here, such as its name, pins and logs, is lost, even if the
move is undone, and it lists only the turns since the message taken back.
The same goes, without the last part, for a conversation whose file Codex
here no longer finds. Codex will not delete its copy while another
conversation forks from it, and the move then stops with nothing changed.

A move also stops, with the reason on the line, when the agent says a
conversation of that version cannot be placed here, when its machine
cannot be reached, when the
project is not open here, when there is no commit to go on from, and when
what Chord keeps of earlier moves cannot be read. Differences that lose
nothing, such as another system or another version of the agent, are not
asked about.

The work goes to this checkout when it is clean and no session here runs
in it, or else to a new worktree named for the branch.

While the session moves, the line says where from and, while something
large is fetched, how much of it has come, as in “Moving here from Studio…
6 of 18 MB”. The composer takes no message then. Cancel stops the move
until its home is being written, and what it did here is undone. A move
that fails undoes what it placed and says that the session is still on the
other machine, with the reason in the tip and Try again. When a third
machine took the session first, the line names it, and nothing stays here.
The working tree is never left half laid.

Where the session arrived, a line in the conversation says when it moved
here and from which machine, with the folder and the branch in its tip.
Undo beside it moves the session back. It is offered, after a restart too,
until work goes on here: the first message, an answer to a question or a
permission that came along, a command, a review, a compaction or a goal
ends it. It makes no difference which device that comes from, so a message
from a phone ends it as well, and so does one that was already waiting for
the session and is sent as it starts. A session that brought queued
messages, one in a terminal and one archived here cannot be undone either.
After that, Move here on the other machine does the same. Where Chord cannot
write down that work goes on here, or cannot read what it keeps of the moves
that can be undone, it refuses the message and says why, since the session
could otherwise still be moved back.

Undo ends the session's run here first. Where that is not possible, as for
one that runs in a terminal of another window, nothing moves, and the line
says that the session is still here, with the reason in its tip. Files and a
conversation changed here since the move stay as they are, and the
session's line says so once it is back. Where a third machine took the
session meanwhile, the line names that one.

The account may not answer whether the session went back. It may then be on
the other machine already, so it goes on nowhere here: it does not start,
and it takes no message from any device. The line says that it is moving
back, with the reason in its tip, and Chord asks again by itself, at
growing intervals of up to a minute and after a restart, until the account
answers. It asks at once when this machine signs out, in, or in to another
account. A message that was waiting here for the session keeps waiting,
and is sent if the session stays. Where the account could not be reached
to begin with, nothing was sent to it, so the session is still here and
Undo stays.

A session that was archived on the other machine by the time the account
answers does not come back. Its row here closes, and a word in the status
bar says so. Its conversation stays here, under Earlier.

Signing out asks the account about such a session first. Where it still
does not answer, or this machine was signed out in another way, the line
says that the session may be back on the other machine and that signing in
finds out. Signed in to another account, it asks for the one the session
moved here in, and where that one was deleted it says that Chord cannot
find out. In each case it offers Start it here anyway. Chord asks before it
does, since the session could then run on both machines. After signing in
again the account is asked instead.

Once its home is here, the session opens in this project as a session in
Chord, whatever way the agent's sessions run, so the agent can be told
what changed. Ahead of the first message you send it goes one line: where
it moved from, what came with it, and what was left out. The thread shows
that line quietly under your message. The agent is told once; a message
that fails, or a rewind past it, gives the line to the next one, after a
restart of Chord as well. You can
reopen the session in a terminal afterwards; the line then waits for the
first message sent to it in Chord.

A question or permission the session waited on there comes back on its
card when it resumes here, as after a restart of Chord, while its
conversation still ends at the call that asked. The account carries what
it waited on with the conversation; [sessions in
Chord](../integrated.md#across-a-restart) has the rules.

When the account's answer on the home cannot be read, it is not known
whether the session moved here. The conversation and the work stay in
place, and Chord asks the account again by itself, at growing intervals of
up to a minute, until it answers. The line goes on saying that the session
moves here, with the reason in its tip. Such a move is saved, so it goes on
after a restart. An undo that stopped partway is finished the same way.
Before any undo removes anything, the work is read again, ignored files
included. When it changed since it was laid, or the saved move cannot be
proved, nothing is removed, and the line offers only Keep it as it is,
which keeps everything and forgets the move.

The saved move also stands until the session is written down as one that
moved here, which is what gives it its row where another machine sent it.
Where that cannot be written, Chord tries again in the same way, opening
the session's project if it has to, and the session is not lost meanwhile.
A list of the moves here that is damaged is set aside under another name
beside it, and a new one is begun. Sessions that brought queued messages
are listed apart, so an earlier version of Chord does not offer to undo
their moves.

A session that is sent here while it still has a row here, since it went
from this machine before, starts where its work was placed now, and that
row gives its place to it. Each arrival gives a session its row once: one cut
off before its row was saved gets it at the next start, and one you close
stays closed until the session comes here again.

A session waiting for folder trust keeps its row and its question across
a restart. A failed start keeps its row and the reason it stopped. Both
appear on your other computers when the destination runs a version
that lists failed starts. A failed start alone asks for no permission.
Opening a failed conversation tries to resume it on its computer.
A terminal must start there first.

After five retries without a row, the sending computer points you to
the project's past sessions and folder trust on the destination. Leave
the session selected to open it when the destination lists it.

A move that waits for the account has its row in its own project
while that project is open and in use, or else in the
project in use its checkout lies in. Any other, one whose project is not
open or is folded under Inactive, or whose saved record names none, has its
row in a fold named Waits on you, with how many, as in `Waits on you · 1`.
The fold is pinned at the foot of the sessions pane, below the projects and
Inactive and above the chat bubble, and is there whether or not any project
is open. It stands open until you close it, opens again once it has
emptied, and is not there while no move waits in it. Selecting a row in it
shows the move's line in the conversation's place, and opens the project
when the account has the session here. A move whose project is opened goes
to that project.

### Moving a session to another machine

Move to in the menu of a session's row lists your other machines and sends
the session to the one you pick. It is there for a session of this machine
that you started yourself and that has a conversation to go on with,
once your account has another machine. A
session in a terminal can be sent as well.

Move this session to… in the command palette lists the same machines for
the session on screen. Type to narrow the list. Backspace in the empty
field returns to the commands. Neither move command appears while that
session is moving.

A machine that can take the session is listed first when the menu opens,
and the order stays while it is open. One that cannot is grey, with the reason under its name, such as since when it is asleep or
offline, that it is not open to your other machines, that it is a server or
needs a newer Chord, or that the agent is not there. Chord
asks each machine that is online each time the menu opens. One that turns
out unable goes grey in its place, and the keyboard stays on the machine it
was on. One that has not answered can still be picked, and the line says
why if it could not take the session.

Before cloning the project, Chord asks the other machine about the agent,
its version and the session's account, even when the session has not yet
appeared there. The menu names a missing account. You can still pick that
machine. The dialog asks about the account before the clone starts. It
offers another login there and says whether the conversation
will resume whole or [go on from its notes](#going-on-from-the-notes).
When the source cannot read the size or the destination does not report
its notes setting, the question says only that earlier messages stay
readable. The arrival line says how the session resumed when the destination
reports it. An older Chord that cannot check an unlisted session checks for
the agent first and may only find a missing account after cloning.

Move to can warn that Codex appears signed out. The destination checks
for a Codex configuration, a credentials file and the environment
variables `OPENAI_API_KEY` and `CODEX_API_KEY`. It warns only when all
four are absent. It leaves the keychain alone. Move anyway goes past
the warning.

A move this way is the same move as [one made from the other
machine](#moving-a-session-here), and the line above the composer says how
it stands in the same way. A running turn finishes first, and so do the
sessions this one started, unless you choose Move now. You can go on
writing until then. What stands in the composer by then goes along, not
sent, with its pictures, its mentions and the files of the project, and
comes back with Undo. A file from outside the project stays here, since an
agent on another machine cannot read it, and the composer names it. Queued
messages go along and are sent there. The dialog asks before the move goes on when:

- files cannot move, or the work is not carried at all. Move without it
  leaves them on this machine;
- the account the session uses is not on the other machine. Your Default
  account there can be used instead, unless it is the one missing. Signing
  in to another account has to be done on that machine;
- placing the conversation replaces an older copy the agent has there.

In either direction Chord keeps the selected checkout throughout the
move. It maps the session’s working folder into that checkout and checks
trust there as soon as the folder and login are known. The dialog on the computer you are using
names the target, login and computer. **Trust and move** grants trust
only after the destination checks the target again. Cancel at this
check leaves the original run alive. A checkout that has yet to be
created or an older destination that cannot identify the login leaves
the trust check to startup on arrival.

What can be asked is asked before the session stops. Anything found once
it has stopped is asked after it was let go again, so it can be used here
while the question stands.

The other machine places the conversation and the work, and goes on with
that if the connection is lost. When it has not been heard from for a
while, this machine ends [the hold](#holding-a-session-for-a-move), and the
account's answer says where the session is. Until the account answers, the
session goes on nowhere here. A session that was running goes on here
when the move fails. Its row keeps its place and says when the move
needs an answer or failed, even while another conversation is open.
Closing a session here cancels an unanswered Move to question.
Select the row to try again or dismiss a failure. After cloning, the
dialog names the clone location. When a move stops after cloning, the
line says why and where the clone remains.

In both directions, a restart turns an unanswered question or a wait
for setup into a stopped move. The line keeps the question and any
clone location. Try again checks the move afresh. Dismiss clears the
line, as does the session arriving or being removed.

When the session on screen moves, Chord [opens it live on the other
computer](#opening-a-session-on-its-machine). The sessions pane selects
that computer and the session. All stays selected when you are looking
at All. Switching to another session before the move finishes leaves
that session on screen.

Under this computer the row keeps its place and shows the other computer's
name as a tag. Selecting it opens the same live session. Move here in the
row menu or the header tag brings it back. Removing the row from this
computer's list leaves the session running and listed on the other computer.

One line above the composer says when it moved and where, with Undo. Undo
asks the other machine to give the session back, by the rules an [Undo
there](#moving-a-session-here) has: files and a conversation changed there
since stay on that machine, and the line says so. It is offered, after a
restart too, until the first message sent there, and not for a session that
took queued messages along. The other machine says whether it can be
undone, so Undo appears once that machine has answered. When the session
went on there in another way, that machine refuses.

Undo names the move it is for. One that reaches the other machine late, when
the session has moved there again since, leaves the newer move alone. When
no answer to Undo comes back, Chord asks the account itself where the
session is, not what this machine last read of it, and until the account
answers the line goes on saying that it moves. When the session comes
back, Undo on either computer returns the live view to the original row
with its unsent draft. Messages refused during the return go back into the
composer in the order sent, ahead of the draft, with their pictures and
file mentions. A refused shell command goes after the draft with its
`!` so the draft does not become part of the command. A different session
on screen stays there.
When the session stays on the other computer, the line says so and the
live view stays open there. Move here can bring it back once the other
computer is reachable.

### Holding a session for a move

The machine a session is on stops it before the other takes it. The desktop taking the
session asks for that, and a desktop [sending
one](#moving-a-session-to-another-machine) does it itself, for the machine
the session goes to. You can leave
the turn to finish, choose Move now to interrupt it or Cancel. The move
also waits for running sessions this one started. A question or permission
ends the wait. Chord saves the request and ends the process without
answering it. A message the agent has been given and has not started on
counts as a running turn.

Before cloning or stopping the session, Chord checks for a stored
conversation on the source. Chord follows missing conversations back to
the newest stored one. It skips the history lookup when it can move the
current conversation directly. It stops before an earlier ID shared by
two live sessions. Without a stored conversation the session stays put.
When a missing transcript leads Chord to move an earlier conversation,
the arrival line says so.

While a briefing waits for the first message, the earlier conversation
moves even when a command has created a transcript. When no earlier
transcript remains, Chord moves the newest one it found. The arrival
line says when command history stayed behind. With notes on, Chord rebuilds
the briefing from the placed conversation so it names the local
transcript and uses the local note numbers.

In either direction, when both machines support moving notes and have
notes on, Chord sends the brief, all notes with their replacements, and
open and closed items in a separate encrypted stream. The receiving
machine keeps the newer brief and merges the two histories. Each brief
is dated at least one second after the one it replaces, even across
machines whose clocks disagree. Chord remembers which versions each
brief replaces. When both machines changed it independently, Chord saves
the other brief as a note. Equal dates are settled by text order.
The restart list uses the dates of notes and items, with local numbers
breaking ties, so importing older notes leaves newer ones visible.

Closing an item on either machine keeps it closed. An open item missing
from the other machine stays open. A move can finish without notes.
The arrival line says when they could not be read, sent or saved, and
when they did not fit. When queued messages leave too little room for
the notes stream reference in the session record, Chord sends a size
warning in its place. When even the warning does not fit, the session
moves without notes and the arrival line says nothing about them.
Switching notes off suppresses the warning. With an older Chord the
session moves without the notes.

The source checks the home when the move starts and again when the
session is ready to stop. While waiting it retries lost replies under
the same claim. During upload, five consecutive lost replies end the
wait when the source reports failures. For older sources that can
restart a failed upload on the next poll, five losses in total end it.
A failed conversation or work upload ends the move.
The line says where the session is and why the move stopped.
Cancelling during the wait creates no session record.

The source records the session, the destination, the claim and queued
messages on disk, those of an earlier move that were not sent yet
included. [Messages from a phone and saved ACP command results](../integrated.md#when-the-session-moves)
go along when the destination can take them. A held session takes no
messages and cannot start again,
including after a restart or from a phone. A record of a hold that cannot
be read holds back its own session and no other.

The source saves fresh stream IDs on disk before uploading the encrypted
conversation and work. It checks that both fit together within the account’s
storage limit before uploading either. Once both are ready, the source offers the exact
versions to the destination with the pending requests, queue and details
needed to place the session. A request or queue too large for the account
record stops the move. Only the named destination can use the offer. It
writes the conversation, work and a record of the placement and offer to
disk before asking the account to make it the home. Only the new home can
resume the placed session.

The claim or its withdrawal clears the offer. Once the source reads the
new home or confirms the withdrawal, it records all the streams for deletion
before releasing the hold. It retries interrupted deletions after a
restart or reconnection, even with Sessions off. At sign-out Chord tries
for up to two seconds, then leaves unfinished deletions listed for the
next sign-in to that account. A failed upload, Cancel and Take back use the
same cleanup. Undo uses the original files and requests kept on the
source. It needs no copy in the account.

The account keeps the session token, project
identifier, home, machine identifiers, move time and recent claim IDs.
When the destination can report what it took, it includes the commit,
working tree and staged tree IDs and the snapshot time. These let the
source recognise work that went along without keeping a branch for it.
Machine names come from the account's device list. The session record
keeps no title, notes, messages, requests or work.

Take back on the source cancels a hold. Cancel and Take back each write
to the same version of the account record as the claim. Only one write
can succeed. A lost connection leaves the session held until the account
answers. After a restart or when the hold is no longer renewed, the source checks the home and cancels any outstanding claim before it
allows a new start. The desktop the move was made on renews the hold every
30 seconds, and again after 5 seconds when a renewal fails. After 90 seconds without
renewal the source tries to cancel it. A timeout alone never releases the
session.

When the account answers that the session's record was deleted, what the
source does depends on which machine deleted it. When the source deleted
it, or no machine had claimed it, the source releases the session with its
queue. When another machine deleted it, the source shows the session as
continued on that machine and does not start it or send its queue, also
after a restart. A machine deletes only sessions it is the home of, and
reads the home again before each try, so a deletion it had waiting is
dropped when another machine claimed the session meanwhile. An older
version deletes such a session all the same, and then no machine has it.
For that the session's view on the source has [Start it here
anyway](#after-a-session-goes-on-on-another-machine). It asks the account first and refuses when the
session is there again on another machine. The queue then waits for the
next start on the source, and a message the other machine had sent already
is sent twice. A message from a phone is not sent again: the phone says
that it can't tell what became of it. A question or permission the session waited on is not put
back.

The destination may lose the answer to its claim. It then keeps the
placed session and its work until it can read the home, even after signing out and in again.

Chord takes back the moves from this machine before it signs out or deletes
the account. A session still held after a sign-out keeps Take back, which
works once the machine is signed in to the same account again. When the
account is deleted from another machine, the account cannot confirm where
the session went, so it stays held. The account keeps its home record
until its move is settled.

The account record names the claims that carried a queue, so each queued
message waits on one machine only, for the next start there. They leave
any pending question or permission open. A message that cannot be sent is
kept for the start after, with a notice in the conversation, and the
messages behind it are sent.

A desktop without support for this transfer needs a newer Chord.
The move stops before the session is interrupted.

### Opening a session on its machine

A click or Enter on a session on another computer opens its live
conversation on the machine that holds it. After 300 milliseconds the
conversation's place shows what Chord is waiting for, such as
“Connecting to Studio…” or “Starting the agent on Studio…”, with Cancel.
Chord runs no checks for moving it here. Finding the machine, connecting
and opening the conversation share a 20-second limit. When time runs out,
the line says so.

Cancel, Escape, choosing another session or switching panes stops the
switch. A project can finish opening in the background. Once Chord has
asked the other machine to resume a session, that session still starts
there even if you cancel here.

When the machine cannot be opened, Chord says why. Select the session
again once the machine is back. A [row kept after a
move](#after-a-session-goes-on-on-another-machine) reconnects by itself.

Chord finds the session by its token among [the sessions the
machine holds](../remote.md#the-sessions-a-machine-holds). For an integrated
conversation on the computer’s live list, Chord uses that row and reads
the project details in the background. It checks the host for pending
desktop questions once attached. When the listed run has ended, Chord
checks the list on the host once. The most recent messages appear
first. Show earlier messages reads the preceding part.

You can write while the computer connects or starts the agent. Enter
queues plain messages in order. You can see the waiting messages until
they go. Reloading the window returns them to the draft. Commands wait in the field for you to
send once the conversation opens. Chord checks the run before sending.
Cancelling or a failed connection keeps the words as a draft in this
window for the next opening. An integrated session opens with focus in
its composer.
A session running in a terminal opens that same terminal here.

Even in the middle of a turn, both windows follow the same run. Chord
reads the conversation and the run's current state, then follows its
events. With current versions on both desktops, an integrated session
shows the same cards for starts, extra review rounds, settings changes,
folder trust, opening a page and requests for secrets. Settings and their
Undo belong to the computer running the session. Answer a terminal
session's start or settings question on that computer.

The first answer the host accepts closes the card. Opening a page starts
the local browser before the server receives the answer. Two people
acting at once can both open the page. Both windows see the run end.
A message sent during
a turn waits for its turn. A pending question or permission can be
answered here even after this app restarts. Sessions the other window
started under this session do not appear under its row here.

When an integrated session has no run, its machine resumes the
conversation. Only one start can claim the session. When another window
is already starting it, Chord waits briefly for the run and joins it.
A stopped terminal session must be started on its machine first.
When opening fails, the line says why. A machine too
old to list the sessions it holds needs an update before Chord can open
one here.

The open row is highlighted on its computer and in All.


### After a session goes on on another machine

The source reads the new home and marks its row with the other machine's
name. Its checkout stays on disk. A later move to a third machine updates
the tag. Chord compares the checkout with what the destination took.
When the destination cannot say, Chord treats local changes and unpushed
commits as work to keep. It acts once for that move, even across
a restart:

- a turn still running here finishes; nothing stops it;
- the questions and permissions it waited on here are let go and their
  cards taken down at once, even while a turn runs: they went with it and
  are answered on the other machine alone. One the agent still waits on
  here is declined to it, saying so, and the turn goes on;
- when the checkout holds work newer than what the other machine took, or
  commits it did not get, that work goes to a local branch named
  `chord/kept/<branch>-<machine>-<time>`. No file changes and no branch
  moves. The branch is never pushed and Chord never removes it.

The source keeps the row across restarts. A sub-session keeps its tag
under its starter. Chord asks the destination for the session even when
its last list has no such row. While the destination is still adding the
row, Chord asks again. The live connection supplies the row until the
computer's list includes it. The same [rules for opening a terminal](#opening-a-session-on-its-machine)
apply after a move.

During a brief reconnect you can keep typing in the same composer.
Chord retries a failed connection with increasing waits. While the
destination is asleep or offline, the row shows the last conversation
available here and the disabled composer shows your draft. The Changes
pane names the computer whose files it shows. Leave the row open and it
turns live again when the machine returns. When a setting, update or stopped terminal
prevents opening, the line above the composer explains what to do.
The source never resumes the session or sends its queue. Choose **Move
here** from the machine tag or the row menu once the machine is reachable.

Archiving the session or pruning it from the list on its new machine
releases its home in the account. **Start it here anyway** asks for
confirmation and checks that no other machine has claimed it. The session
resumes from the conversation and files still on this computer.
