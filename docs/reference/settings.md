# Settings

Settings open from the native menu, or with <kbd>Cmd</kbd><kbd>,</kbd>
(<kbd>Ctrl</kbd> on Windows and Linux), over the window. A choice applies
at once.

The tabs down the left include Appearance, Sessions, Agents, Setup,
Harnesses, Your machines, Plugins, Keys and Notifications. Sessions
includes live updates and Agents includes teams. Harnesses holds
[Accounts](#accounts), [Which account](#which-account) and
[Command review](#command-review). Opening the settings again lands on the tab last used, for as long as
the window is open. The dialog follows the look the panes are drawn in. It
has one size for every tab, so nothing moves when the tab changes.

Settings is written over the tabs and the open tab's name over its panel,
on one line, as far from the top of the dialog as from its sides. The
tab's own buttons, such as Check for updates on Plugins and Show welcome
and Check again on Setup, stand on that line beside the close button, and
the line stays while the tab scrolls under it. A tab that needs a word of
introduction opens with it under its name. Below that a tab is sections:
a name over a card of rows that fills the panel's width, with a note on
the section under its card. A list that folds, such as By project, and a
form that adds, such as Add account, are rows of the card they belong to
and open in place; By project says at its end how many projects have an
answer of their own.

Every setting is its name, its control and at most one short line; what a
setting does is described here. Every choice between on and off is a
switch. A row that has been changed from what it started as shows Reset,
and a row that has not shows nothing. The close button at the top right,
or <kbd>Esc</kbd>, closes the dialog.

![The settings over the window: the tabs down the left, and the Appearance tab with its appearance, theme, font and colour choices.](../settings.png)

## Finding a setting

The [command palette](../focus-model.md#the-palettes) finds the settings by
name from the second letter typed. An entry has the row's name, the tab it is on
and, where a word says it, what it is set to. A setting is also found
by other words for it, such as "dark" for Light or dark and "shortcut" for
the Keys tab. Every tab is an entry, and so is every row with a name of its
own. Projects, accounts, machines and agents are found by the tab
or the heading they stand under, and each shortcut by the command it runs.
A row that is not shown now is not found. Plugins, and the state of the
programs on the Setup tab, are known once the settings have read them.

Picking an entry changes nothing. It opens the settings on the tab with the
row in view, lit, and the keyboard on the row's control. For a heading, the
keyboard goes to the first choice under it, and for a tab to the tab. The
light goes at the next key or click.

## Appearance

The tab shows Light or dark, Look, Colour, Compact window, Wrap long lines in the editor, Conversation text size and the two fonts, then
Background image and Custom styles. Background image is a row that opens
the picker under it, says On or None at its end, and is open from the start
while the colour in use has a background.

System, light or dark. System follows the desktop and changes with it.

## Theme

Modern or terminal, modern to begin with. Modern sets the chrome in the
sans, in sentence case, with soft corners: the sessions pane, the pane
headers and the status bar lie on the window's ground, its darkest tone,
and what the other panes hold stands on it as rounded cards. Terminal is
mono chrome, small capitals, square corners and panes drawn as boxes on the
ground. Either way nothing is drawn between two panes: the gap is the
divider, which shows itself as the pointer nears it, as
[layout](layout.md#dividers) describes. The focused pane is marked in the
accent either way, its title with it: an edge along its card's top under
modern, the pane's own border under terminal. Both use the same colours, so
the appearance and the palette hold across either. The system's
increase-contrast setting brings plain lines back in both: an outline round
each card and box, and a line in each divider inside a pane.

## Compact window

On or off, off to begin with. On, the projects and sessions pane leaves
the layout and slides in over the other panes from the window's left
edge, when the pointer reaches it or the shortcut that goes to the pane is
pressed; [layout](layout.md#compact-mode) describes it. The section names
that shortcut as it is bound.

## Word wrap

On or off, off to begin with, one choice for every file. On, the editor
breaks a long line at its edge instead of scrolling sideways; [the
editor](../editor.md#long-lines) describes it. The same choice is made from
the command palette and by a shortcut, and the row, the command and the
shortcut always show the one value.

## Font

Two families, chosen apart: the one the terminal and the editor draw in and
the one the rest of the app is set in. Each starts on the machine's own, the monospace
and the sans the system draws with; the terminal can have IBM Plex Mono or
JetBrains Mono instead, and the interface IBM Plex Sans or Inter, all four
shipped with the app. Each name is shown in its own face, and the row says under its name that System is what the machine has. A change reaches
every open terminal at once, which measures its grid again and tells the
process the size it now has, so there is nothing to restart, and the editor
with them.

## Conversation text size

90, 100, 110, 125, 150, 175 or 200 % of the look's own size, 100 to begin
with, one choice for every in-Chord conversation, quick chats among them. The
row has a button for smaller and one for larger, and the
[zoom shortcuts](layout.md#zoom) step through the same sizes. It sizes what is
said, what stands beside it, the questions an agent asks and the field a
message is written in. The controls under that field keep their size.
A change of size leaves the line at the top of the view where it is, and a
conversation at its foot stays there. The name of a file opened from an answer
stays where it is instead, until you scroll or press in the thread. Terminals and the editor have sizes of
their own. The size is kept in the
window's storage and not in the settings file, so each machine has its own.

## Colour

Five palettes: teal, indigo, amber, rose and mono. Every colour in the app
comes from a small set of semantic tokens, ink, surface, rule, accent, add,
del, and a palette restates the accent and the cast of the greys for both
appearances while add and del stay what they are. The terminal's sixteen
ANSI colours are derived from the same tokens, so the harness's own interface
sits in the palette rather than beside it, and the editor colours code in
those sixteen too.

Themes of your own sit after the five. A theme restates some of those
tokens, for the light appearance and the dark, and may set a few measures of
the chrome's shape: the corner radii and the padding inside a pane. A token
it leaves out keeps the teal palette's value, and a colour it sets only for
light gives way to teal's dark value in the dark, so a theme never paints
the light ground into the dark appearance. Colours are taken only as hex and
measures only as whole pixels within a limit, so a theme can recolour and
reshape the window and do nothing else. A theme is chosen like a palette and
deleted with the cross beside it; deleting the one in use goes back to
teal. A theme colours the editor's code through the terminal colours it
sets. An agent can make one for you, as the next section describes, and the
file described under [where they are kept](#where-they-are-kept) holds them
for editing by hand.

## Background

A colour or a gradient of up to three colours of your own behind the
window's chrome. It colours the chrome: in the modern look the window's
ground, with the sessions pane, the pane headers and the status bar on it,
and the settings' tab column. The cards, with the terminal,
the conversation, the diff, the editor and the viewer in them, stay solid
unless [Cards](#cards) lets a little of the background through them. In
dark the ground under the colour is the chrome's darkest tone, so the
headers on it stand apart from the cards below them. In the terminal look
it shows in the ground between the boxes and in the status bar, with no
grain.

Each palette and each theme of your own keeps a background of its own, so
choosing another colour brings its background with it, and one that has
none shows the plain chrome. A theme taken away takes its background with
it.

The section has a colour pad. A colour's angle on the pad is its hue and
its distance from the centre how much colour it has. A click places the
first colour, and dragging a colour repaints the window as it moves, once
a frame, wherever the pointer has got to; what is let go of is kept, and
only then written to the settings file. The sliders repaint the same way.
While a colour moves, the gradient is drawn coarser so the window keeps up
with the pointer, and a moment after it stops the gradient is drawn again
finely enough that no steps show where the colour changes steeply, on a 4K
screen or a screen of twice the density. A
harmony keeps the colours a fixed turn of the hue apart: single holds
one, complementary two opposite each other, analogous
three close together, 50 degrees either side of the first, and triad three
evenly spread. The first colour is drawn larger. Dragging it carries the
others with it, each keeping its own turn from it, and dragging another
sets them free. The plus and minus under the pad add a colour, up to
three, and take one away. A second colour is placed opposite the first,
and a third makes three close colours around the first, since colours
near in hue belong together and mix cleanly; to two colours placed freely
the plus adds one close to the first, on the side away from the second.
The minus shows the colour it takes, which is the one last moved or
focused and has a white centre on the pad. Taking the last leaves none. A row of ready-made
backgrounds sets the colours and keeps the strength and grain, and None
goes back to the plain chrome. Strength runs from a calm tint to the
colours themselves, as the next paragraphs describe, and grain lays a fine
speckle over it. Two small windows show the choice in light and in dark.

By keyboard each colour on the pad is a stop. The left and right arrows
turn its hue and the up and down arrows give it more or less colour, by
more with <kbd>Shift</kbd>; <kbd>+</kbd> adds a colour and
<kbd>Delete</kbd> takes the focused one away. With no colour on the pad,
the pad itself is the stop and <kbd>Enter</kbd> places one in the hue of
the palette's accent. The harmonies and the ready-made row are one stop
each, walked with the arrows.

One choice serves light and dark. The pad sets the hue and how much
colour, and the chrome it lies on sets how light it paints, read from the
palette's own colours, so a theme that is dark in both appearances is
painted dark in both. The Strength slider runs from a calm tint to the
colours themselves, and is even to the eye: each step changes the picture
by about as much as any other, light and dark taken together, from the
faintest tint to the full colours. Its first sixth is the calm tint
showing through the chrome's own ground: light on a light chrome and dark
on a dark one, at about the lightness of the chrome's darkest tone, so the
tinted ground stays below the cards, with more colour at the rim on a dark
chrome, since near black the screen shows little of it. At 16% the calm
tint shows whole. From there to 100% the colours rise to the lightness and
the colour the pad shows them in, so at full strength the chrome is plainly
the colours on the pad, in light and in dark, and in either look. Each hue
rises as far as the screen shows it fullest, within a limit: pinks, reds,
blues and violets to a middle lightness, and yellows, limes, greens and
cyans lighter, where they read as themselves rather than as olive or teal.
The arrow keys move the slider a step, and with <kbd>Shift</kbd>, or Page
Up and Page Down, a tenth of the way, as with grain and cards.

The settings file keeps the strength as a number from 0.1 to 1, in
thousandths, along the same path at its own pace: up to 0.6 it is the share
of the calm tint that shows through, at 0.75 the tint shows whole, and at 1
the colours are the pad's. The slider shows 0.6, where a new background
starts, at 10%, 0.75 at 16%, 0.85 at 50% and 0.9 at 66%.

Text on a tinted part is judged at the worst point of the gradient behind
it, grain included. Where a text would fall under a contrast of 4.5 to 1 it
is drawn stronger, darker on a light chrome and lighter on a dark one, just
as far as 4.5 to 1 takes it. Where that way cannot reach 4.5 to 1, as on a
dark chrome whose colours have risen to a middle lightness, the text heads
for black or white instead, whichever reads better there, and so do the
lines, a chosen row and a chip on a tinted part, such as the switch at the
top of the changes pane.

Up to 16%, while the calm tint rises, the text is the palette's own, each
drawn just strong enough to hold 4.5 to 1. Above it, where the colours
rise, once the secondary text would have to be drawn stronger as well, or
the text has turned, and black or white reads well clear of 4.5 to 1, the
text keeps its steps. The main text is then black or white itself; the
secondary text is a step from it toward the colours behind, halfway by
contrast between it and 4.5 to 1, and the quiet text a step further, at
4.5 to 1. The accent and the colours of added and removed lines are drawn
lighter or darker in their own hue, so they keep their colour beside the
black or white. Where even black or white only just reads, every text is
drawn as strong as the colours allow. The colours are never held back for
the text: where even black or white reads under 4.5 to 1, a quiet line
under the section's controls says how low and in which appearance, and
the choice stays as it is.

A hovered or chosen row on a tinted part lets the ink or the accent
through rather than laying a solid patch over the tint, and is judged the
same way. A menu or a popover opened from a tinted part stands on its own
surface and keeps the palette's text.

Every line the window draws stays. With a background each line on or
beside a tinted part is the text colour let through at one amount for the
whole window, so it takes the colour of what it crosses, stands off a
tinted part as far as the plain line stands off the plain chrome, and
lines that meet are one paint. In the terminal look the boxes' outline and
the status rule take the background, which shows in the gap between them,
and the rules inside a box keep their colour while the box is solid. A
divider's grip and line, the focus rings, the focused pane's mark and a
chosen row stay in the accent.

The system's increase-contrast setting, or a contrast theme that forces
the system's own colours, sets the background aside, with every line and
text as they are without one and every card solid, and the section says
so, with Cards greyed out.

### Cards

Cards, under strength and grain, lets a little of the background show
through the cards as well: the panes in the modern look, the boxes in the
terminal look, and what stands over the window, such as the settings, the
palette and a menu. It runs from none, the default, to 100%, where a card
shows the calm tint as fully as the chrome shows it at 16% strength. A
card keeps its own lightness while it takes on the colour, and takes it
from the calm tint at every strength, so above 16%, where the chrome takes
the colours themselves, the cards keep what they hold on their own ground.
It does nothing while there is no background, and each palette and theme
keeps its own share with its background. The settings file keeps it as a
number from 0 to 0.25, a quarter of what the section shows.

A card shows the background soft: the gradient, with the grain blurred
into an even veil rather than speckled. Everything inside a card takes
the card's paint, so nothing in it looks patched: a list beside what is
read lets the background through its own step toward the ground, and a
hovered, chosen or selected row, a field, your message, inline code, a
diff's rows and a find match let the ink or the accent through rather
than laying a solid fill over it. A plugin's page has no ground of its own
while a background shows, with or without Cards. A menu or popover takes the card's tint
from the background, never from what is under it. In the terminal look
the rules inside a see-through box are the text colour let through, as
the lines on the ground are. The browser pane's page and media such as
images stay as they are.

A terminal on a see-through card shows the card through its ground, and
its selection is the accent let through. Rows and cells a program paints
in colours of its own, such as a diff in Claude Code or an inverse status
line, keep them. While Cards shows anything, a terminal is drawn the way
the rest of the window draws text rather than by the GPU, which on a clear
ground draws glyphs too thin to read dark text on a dark colour. Drawn
that way, the box and line characters a program frames itself with, such
as Claude Code's input box, are the font's own and can show small gaps at
their joins, and a flood of output costs the window more. Where Cards
shows nothing, terminals are drawn by the GPU as before.

Text on a card is judged as text on the chrome is, at the worst point of
the gradient behind it, and the app's own text is drawn a step stronger
where it would fall under 4.5 to 1, quiet text included. A terminal draws
its sixteen colours as they are, so one of them that holds 4.5 to 1 on a
solid card can fall under it on a see-through one; a white card in light
cannot keep its lightness and darkens a little toward the colour, so that
happens most in light. In dark a card that lets much of the calm tint
through can come near the ground around it. The share asked is let through
whole either way, and the quiet line under the section's controls says
when a terminal colour reads under 4.5 to 1, or the cards barely stand off
the window around them, and in which appearance.

## Custom styles

A stylesheet of your own, `user.css` beside the settings file, laid over
the app's own when this is on. It can restyle anything, and it can load
nothing: a sheet with an `@import`, a `url()` that is not a `data:` url, an
image function that takes an address, or a backslash escape, which could
spell one of those out of sight, is not used, and the section says why.
It is off to begin with, and turning it on is kept with the rest of the
settings.

The sheet is set aside while the settings are open and while the app asks
you something, such as whether an agent may start a session or change a
setting. A sheet can dress anything up, and a question has to read as the
app's own; the settings being plain is also the way back from a sheet that
has made the rest hard to use. Turn Off Custom Styles, in the app's menu on
macOS and in the menu at the top left elsewhere, turns it off from anywhere
by writing the settings file itself.

A sheet holds up best aimed at what stays put: each pane is a
`section[data-pane]`, named `sessions`, `agent`, `changes` and `terminal`,
with its header the first thing in it; the controls the tests reach for
carry a `data-testid`; and the colours, sizes and shapes the stylesheets
are written in are custom properties on the root, the ones a theme sets
among them. Class names are the app's own and change without notice.

## Live updates

Shown in the Sessions tab as Let sessions talk to Chord, with the line
Shows when a session works, waits or asks. Off is the watcher only, on is
the harness's hooks, chosen once for every project; each project you open follows
it, and a project that should go the other way can say so under By project. A fresh install starts with the hooks on; a setup from before the
choice existed starts with them off, and is told once, in a word over the
agent pane, what turning them on gives, in every project. Turn on there turns them on for
every project, as this section's choice does; Not now puts the offer away
for good. What each means for the changes pane and for a session's
row is in [sessions](sessions.md); what the hooks write and where, and the
tools they bring the agent, is in [hooks](../hooks.md).

## Sessions

How each harness's sessions run: in a terminal, the harness's own
interface, or in Chord, the conversation drawn by the window. A new install
begins with every harness that can in Chord, written down at its first launch.
An install that was used before the choice was written, its welcome gone
through or a session kept, begins with a terminal. A harness the core says it can drive in messages offers the
choice, and the tab says a harness that runs only in a terminal does. A
session that follows a workflow runs the way its orchestrator's harness is
set, as any other does. A change moves the sessions already open as well, each
once it is at rest and opened, as [sessions](sessions.md#when-the-setting-is-switched)
describes, and the tab says so under the choice. A single new session can be
started the other way under Change, as [the palettes](../focus-model.md#the-palettes)
describes, and the project's next ones start that way until this choice is
switched. What an
in-Chord session is like is in
[sessions](sessions.md#sessions-in-chord), and the mode it starts in,
which is the one the harness's own settings name as for a terminal session,
in [sessions in Chord](../integrated.md#the-mode-a-session-starts-in). It is the
user's to change, and an agent's settings tools refuse it.

What a new session starts on, for each harness: the model, the effort and
the mode the user last chose for it, as
[sessions in Chord](../integrated.md#what-a-new-session-starts-on) describes, or the
harness's own defaults where nothing is kept. Codex's Auto review is kept
as Auto with Codex's reviewer beside it, so a version of Chord that does
not know Auto review begins in Auto. Codex's line also names the speed,
the summary and the web search kept for it, and while Codex runs in a
terminal it says under its name what a terminal session starts with of
those, and that Codex's own `/fast` changes the speed there. Each
harness's line says what it keeps, and Use defaults beside it lets go of
all of it. Choosing the
harness's own default model on a chip lets go of the model alone. The
choices are kept by the window as the user makes them, and an agent's
settings tools refuse them. Whether a Claude Code conversation goes on by
itself once a usage limit resets is kept the same way, from the chip on a
conversation's composer, as
[sessions in Chord](../integrated.md#going-on-after-a-limit) describes; a file from
before has none, which reads as off.

Whether you are asked before every session another session starts. Off to
begin with: a session that starts one in its own project, on its own harness
and account, goes ahead without a question, and the session begins in no
more than the starting session's own mode. In that project a team lead
can also start a teammate on another harness or login without a question
when it leaves the account to Chord. A start from a Claude Code
session in a terminal whose hooks have not said its mode, as with hooks
off, is put to you, and so is a start anywhere else. Every time puts each
one to you, in the starting session's own project too, with Allow once or
Don't allow. While Every time is on, Chord sets saved answers aside.

Each **Always allow in this project** answer appears below the switch.
The row names the project sessions start from, the destination when it
differs and the account. A harness named there is the only one the
answer covers. See [what the user is asked](../orchestrator.md#what-the-user-is-asked).
Remove takes back that answer in every window. Removing either project
or the account removes its answers. Renaming an account keeps them.
A new account with the same name starts with none. Changing the set
of separate logins ends the answer for those logins. A harness set to
Default has its own answer, which ends when it gets a separate login.

Answers stay on the computer that [conducts the call](../remote.md),
even for a project on another computer or a server. They never sync
through the Chord account. Only you can change the switch or the answers.
An agent's settings tools refuse both.

How long a past session stays listed under its project: forever, 30 days,
7 days or 1 day, forever to begin with. A session this app ran is listed
under its project, one line with its time, ready to resume, as [sessions](sessions.md#past-sessions)
describes. Left unchanged for longer than the span chosen, it goes behind
the project's Earlier line with the rest of its history instead, where it is still
there to resume and to search; a row left from the last quit, with nothing
running behind it, goes the same way. Resuming one brings it back to the
list. Nothing is deleted: the transcripts are the harness's own and stay where
they are.

How long a project stays in the sessions pane's list unused: 1 day, 7 days,
30 days or Never, 7 days to begin with. After that it folds under Inactive
at the foot of the pane until it is used again, as
[sessions](sessions.md#active-and-inactive) describes; a project with a
session running or waiting for you stays whatever the span. Never keeps
every project in the list.

Where Claude Code sessions compact their conversation, in tokens of
context, under Claude Code context: one figure for the sessions the user
starts, kept as `ownCompactAt`, and one for those another session starts,
kept as `startedCompactAt`. Both are empty to begin with: the user's own
sessions are then left to Claude Code, and started ones compact at
300,000. A figure is a whole number from 100,000, the fewest Claude Code
takes, to 1,000,000. Typing none in either field chooses Claude Code's
own limit, which the field shows as None and the file keeps as `"none"`.
An empty field is no choice, written as null, and a file from before has
neither, which reads as empty. A session takes the figure when it starts
or is resumed, through Claude Code's `--autocompact` flag. A started
conversation in Chord goes on from its notes at its figure rather than
compacting, and Claude Code is given a figure 100,000 tokens above it, as
[going on from the notes](sessions.md#going-on-from-the-notes)
describes. A conversation
running in Chord whose figure changed takes the new one with the next
message sent to it while it rests: before the message goes, its Claude
Code is ended, and once it has ended it is started again as a resume of
the same conversation, on the model, effort, mode, account, folder and
workflow a resume keeps. A mode, model or effort the user chose that the
old run had not answered yet, or chose meanwhile, is made on the new run
before the message goes. Messages sent meanwhile, by the user or by
another session or a plugin, wait for the new run and go after the one
that started it, in the order sent. Once the new run is up the thread
says so. Permissions allowed for the rest of a run alone end with the
run, as on any resume, and where there were any the thread says they are
asked again. The session cannot be reopened in a terminal until the new
run is up. Where the old run has not ended after twenty seconds, or the
new run does not start, the session shows it failed with the reason, the
messages fail with it, and the user's own words go back to the composer;
the old run's end, when it comes, changes nothing. One at work, asking,
or with a background task, a scheduled wake-up or a message waiting,
takes the message as it is, and one nothing is sent to keeps running as
it is. A session in a terminal keeps the figure it started with until it
is next started or resumed.

Your own setting or variable wins: where `CLAUDE_CODE_AUTO_COMPACT_WINDOW`
is in the environment or the `env` of a Claude Code settings file, or
`autoCompactWindow` is set in one, for every model or for one under
`modelSettings`, the flag is left out, and a changed figure starts
nothing again. They are the user's to change, and an agent's settings
tools refuse them.

### Keep notes

Whether sessions keep [notes](sessions.md#notes) and go on from them, on
to begin with, kept as `notesOn`. Off, a session is not told to keep
notes, and its note and notes tools are neither listed nor answered: a
call says notes are switched off. The start tool no longer says a session
resumed may go on from its notes. A stored conversation taken up again is
resumed whole, however large and cold, where it would otherwise
[go on from its notes](sessions.md#going-on-from-the-notes). One going on
by itself once a usage limit resets is not started again: the session at
rest is sent the line as it is and goes on with the whole of its
conversation, and where it is not at rest by then the conversation says
so. A conversation too large for the model is left to the harness's own
compaction. The notes already kept stay where they are, and Show notes
still shows them. A session connected before the change keeps the tools
it was told of, and they answer as the switch now stands.

### Let Claude Code list its steps

On to begin with. Chord asks Claude Code to give newer models the tools
to keep [a list of steps](sessions.md#the-agents-steps). Using them takes
time and tokens. Off leaves the choice to Claude Code. Lists it sends
either way still show. The choice applies when a conversation in Chord
starts or resumes, on this machine or a remote one. A start or resume
from the phone uses the preference saved on the computer running the
agent. Only the user can change it. A settings file without `stepTools`
reads as on. Versions that do not know the field keep it when saving.

### Agents and teams

Whether [agents](#agents), [teams](#teams) and their approvals are offered,
on to begin with, kept as `agentsOn`. Off:

- the composer has no agent chip and its menu no agent, and a session is
  started as itself; an agent picked for a session not yet sent sets
  nothing, the session back on the model and effort it had and reading
  only no longer, and the mode chip names no agent. The pick is kept, and
  sets the session again once the switch is on, unless a message was sent
  meanwhile, which goes plain and lets the pick go;
- the Agents tab is gone from the settings, and a link to it opens the
  Sessions tab;
- a session's question to start another has no As choice, and a plugin's
  start suggests no agent;
- the start tool has no `agent`, and a start that names one is refused;
- the run's tools, `plan`, `gate_add`, `keep`, `hand_over`, `verdict` and `gates`, are
  neither listed nor answered, and no session shows a run's line;
- no team's run begins: a session picked as a team's lead starts as a
  plain one, which its conversation says, and so does a lead resumed.

[Workflows](../orchestrator.md) are offered to pick for a new session only
while agents and teams are off. While they are on, a project's workflow is
ignored for a new session: it does not start under it, the
[palette](#workflows) and the [composer](sessions.md#sessions-in-chord)
offer no workflow to pick, and As stays available. A session already
running under a workflow keeps it.

A session that already works as an agent keeps working as one. A team's
run already going on is kept as it is, its plan, approvals and verdicts, but
holds nothing: building, a push, a pull request and the lead's stop all
go ahead as in a session of no team, and work the run held when the
switch went off goes through. A session that joins the run while
the switch is off is still counted as its member. Turned on again, the
agents and teams are offered as before, and the run holds again as it
stands.

Both switches are the user's to change, and an agent's settings tools
refuse them. A file written before them has neither, which reads as both
on, and an earlier version of the app keeps both as entries it does not
read. A remote machine follows the two switches of the machine the window
runs on: it is told them when the window reaches it and at each change,
and keeps them in its own settings.

## Agents

An agent is a role: a title, and a description whose first line says in a
few words what it does, which is what a list shows, and whose rest says how
it works. One line under the description says what it runs on: a model on
one harness or the session's own, an effort or the session's own, and
whether it reads only or changes files.

Above the agents, the tab lists the [teams](#teams). It then lists the
agents Chord ships first, Researcher, Developer,
Debugger, Tester, Reviewer, Security reviewer, Cloud architect and Docs
writer, then the user's own in the order they were made, and New agent at
the foot. A lock marks an agent that reads only, and its title says what
that does: file edits are refused, the agent is told to change nothing, and
a command it runs is left to the session's mode.

New agent opens a form: the title, the description, and the line of what
it runs on, which opens to choose the model, the effort, and Reads only or
Changes files. A new agent starts on Sonnet on Claude Code, at high
effort, reading only. The models are those each harness offers, as
[workflows](#workflows) lists them. The efforts are Claude Code's or
Codex's own, and on Antigravity CLI those its list says the model takes,
with none before a list is heard; an effort the agent already names stays
offered. Save keeps the agent, Cancel goes back without it, and Remove, on
an agent already kept, asks once and takes it away. Opening one
of the user's own opens the same form with what it holds. Opening a
shipped agent opens the same form too: a shipped agent the user saved
changed is kept in the settings among the user's own, naming the agent it
ships as, and stands in that agent's place in every list, under the
shipped agent's name as well as its own, so whatever names the shipped
agent finds it changed. Reset to shipped, on one changed, asks once and
puts it back as Chord ships it, as does saving it as it ships. A title is
one line of 40 characters at most, with no character that is not drawn or
that changes how text is drawn, such as a zero-width space or a
right-to-left override, and no other agent's, ignoring case, a
shipped agent's among them, though a changed shipped agent may keep the
title it ships under; a description is needed, of 8000 characters at most;
and the settings hold 32 agents of the user's own at most, the shipped
ones changed not counted. A save that breaks a rule says which under the
form and keeps nothing. An agent the file holds that breaks a rule is
named under the list with the rule, not used, and kept as written. The
agents are the user's to change, and an agent's settings tools refuse
them.

For agents that read only or already have choices, **When at its limit**
under the model and effort holds an optional ordered
list of other choices, kept in the agent's `fallbacks` array. Each entry
names `harness` and `model`, optional `effort` or that harness's setting,
and optional `account` or the session's account rules.
Use the grip to drag a choice, its Up and Down keys, or the arrow buttons to
move it. Remove takes it off the list. An empty list stays folded and leaves
the reviewer waiting for its model. A repeated harness, model and account
blocks Save, even at another effort. Another account makes another choice.
Unavailable choices stay saved and are skipped.

Saving the list allows its choices to start for that role in the lead's
project, including the accounts named there. Ask before every start still
asks. A list received through account sync waits for approval on this
machine before it can be used, as other agent changes do. Older Chord
preserves the list when saving the agent.

Automatic takeover applies to a team's approvers that read only.
Agents that edit do not use the list automatically. The attempt keeps the
list it began with. The [team run](../teams.md#reviewer-usage-limits) describes
the handoff, the reset wait and the approval's record.

Under them, the agents the user installed for the harnesses in the active
project are listed under where each was found. From Claude Code reads the
Markdown files in the `agents` folder of the configuration directory of
the project's [account](#accounts), and From this project those in the
project's `.claude/agents`: a file's frontmatter gives the name, the
description and the model, and its body how it works; one whose `tools`
name only tools that read, Read, Grep, Glob, LS, NotebookRead, WebFetch,
WebSearch and TodoWrite, reads only, and any other tool, Bash or a
server's among them, changes files. Of files that give the same name,
ignoring case, the first by file name is listed, and a file or role whose
name breaks the rules for a title is not listed. Each place lists 64
agents at most and skips a file over 256 KB, and a file in the project
that links out of the project is not read. From Codex reads the roles in
the `[agents.<name>]` tables of the `config.toml` in the home of the
project's account, each with a file of its own giving its model, its
reasoning effort and its instructions; one with a read-only sandbox reads
only. From Antigravity CLI reads the Markdown files in `.agents/agents`,
`.agent/agents`, `_agents/agents` and `_agent/agents` in the project's
folder and in each folder above it up to the root of the repository it is
in, then those in `config/agents` in the CLI's folder in the home, each a
`<name>.md` or an `agent.md` in a folder of the agent's name. A project
in no repository has its own folder read alone, and a file that links out
of the repository is not read. The frontmatter gives the description and
the model, and the name, which is otherwise the file's or the folder's;
the body is how it works. A model named as the CLI takes it, such as
`gemini-4-neon-high`, is read as its family and effort, as the CLI's list
of models reads them. One whose `tools` name only tools of the CLI's that
read reads only. Of agents of the same name, ignoring case, the nearest to
the project is listed and the place lists 64 at most. That is Chord's own
rule: how the CLI itself settles such a clash is not known. A file that
cannot be read, has no frontmatter, or has neither a description nor a
body is skipped.

The Antigravity CLI agents in its folder in the home are the user's own,
installed by them, and run as themselves. A session of Antigravity CLI
that works as one is started as that agent, `agy acp --agent <name>` in
Chord and `agy --agent <name>` in a terminal, by the name the list shows.
The agent then brings its own tools, servers, agents and model, and the
commands and skills the session offers are the ones `agy` lists for it.
Chord tells the session nothing of it and sets none of its model, effort or
reading only, and makes no guess of whether it reads only: `agy` holds it
to its tools. The servers it names run, as the user installed them. An
agent read from a project's folders came with the project's files and is
never run as itself, so the servers it names are never started for it: a
session that works as one is told it as Chord's own agents are. A start
that asks for an agent the project now has one of the same name for is
refused. That check includes file names and declared names, entries beyond
what the list shows, and the resolved workspace's ancestors. Project
entries that cannot be read with certainty also refuse the start. A name
that is a path or begins with an option is never passed to `--agent`.
Links from the home's agents to files outside their directory, or links
for the configuration or agents directory itself, are not trusted to run
as themselves or to supply servers for calls Chord approves automatically.
Each account uses its own Antigravity home. On another harness, an agent
that runs as itself is told as any other.
Opening one shows its description, how it works, what it runs on and
the file it came from; for one that runs as itself, the model its file
names and that it runs as itself, in place of what it runs on. Chord never writes them: they are changed where
they are kept, and a group with nothing in it is not shown.

## Workflows

A workflow says which model a session starts on and which models it may hand
work and review to. It holds a name, the orchestrator's model, and steps in
order. The roles are fixed: the orchestrator is the session the user talks
to, a worker does a piece of work, and a reviewer checks it.

Workflows are kept in the settings file, and no tab shows them: the window
offers [teams](#teams) instead. While agents and teams are off, a workflow
the file holds starts sessions as this section says, and an agent may still change one with the
user's leave, as [an agent changing them](#an-agent-changing-them)
describes. The default and the projects' choices are changed in the file.

A model is a harness and a model name, since a model's name belongs to one
harness. Claude Code offers the aliases its command line takes, fable, opus,
sonnet and haiku. Codex offers Codex first, which means whatever Codex runs
by default, then the models Codex lists, by the names its list gives them.
The list is the one a Codex session gave when it was ready, else one read
for the account of each open project while the [agents](#agents) tab is
open: a Codex of Chord's own is started on the project's machine under the
account's home and asked for its models, once for each account on each
machine while the window is open, and again when the tab is next opened
where it could not say or listed none. Antigravity CLI offers the models
it lists, by the names it gives them, each with the efforts it takes. A
conversation of it lists the efforts of the model it is on alone, so the
CLI's own list is read too, while the agents tab is open, by running
`agy models` on the project's machine, which reaches no model and spends
no quota. A model a later list gives no efforts keeps those an earlier
one gave it. The list is read once while the window is open, and again
when the tab is next opened where the CLI could not say, as when it is
not signed in; until it has said, the agent form shows no group for it.
Where two models' names differ only in a note in brackets, the note is
kept. A model that no list offers is shown by its id.

A step has a name, a kind and the models it may use. The models are any, or
a chosen set across the harnesses, and the first one chosen is the default, the one
used unless the orchestrator has a reason to pick another. A step that does
work says how many sessions may run at once, from one to eight. A step that
reviews says when the work passes: the reviewer approves, the orchestrator
agrees, or both, so at least one is on. Otherwise the work goes back to a
named earlier work step, never to another review, at most so many times,
from one to ten, and then the user is asked.

A workflow has from one to twelve steps and the first does work. A name is
a few words, forty characters at most, and is unique among the steps of a
workflow and among the workflows, of which there are sixteen at most, the
upper and lower case of a letter from A to Z counting as the same. A model is named in
one word of forty characters at most, and a step lists a model once and
sixteen at most.

A fresh install has two workflows. In Build and review the orchestrator is
on Claude's most capable model alias, the Work step is on Sonnet, and the
Review step is on Opus, passes when the reviewer approves and the
orchestrator agrees, and goes back to Work up to three times before it asks.
Direct is for directing work with no review: its orchestrator is on the
same model, and its one step, Work, runs on any model, eight sessions at
once at most, which is as many as a session may run. Its orchestrator hands
each piece to a session of its own and does none itself, as
[orchestrator](../orchestrator.md) describes. A settings file from before
workflows existed gets the same two, and a list written before Direct
shipped is given Direct once, at its end, unless it holds a workflow of
that name or as many as it may. They are ordinary workflows, changed,
renamed or deleted like any other, and one deleted stays deleted. New
sessions follow none until the file names a default or a project's choice.

A workflow in the file that does not read or keep the rules is not used, and
neither is a default or a project choice that names it. It is not dropped:
until it is removed from the file, every write keeps it there as it was
written, with the default and the project choices that named it. Choosing another
default, or another workflow for such a project, takes the place of the one
in the file. Its name stays taken, so no other workflow can be given it and
then be read as the one the file's choices mean. A choice naming a workflow
the file does not hold at all is dropped.

One workflow is marked as the one new sessions start with, and none is a
valid choice. A project can choose another, or none, whatever the default
is. Deleting a workflow that was the default leaves new sessions with none,
and a project that chose it follows the default again.

A workflow also says whether its orchestrator hands out work only as
sessions the user can see, which it does unless the workflow says
otherwise. Its harness's own ways of handing work to agents the user cannot
see are then taken away, as [harnesses](../adapters.md#under-a-workflow) lists,
so every piece it hands out is a session of its own on the sessions pane,
started with the `start` tool; with the setting off it keeps its own
subagents, and their work does not show as sessions. The settings file
writes the setting only when it is off.

A project's workflow is its own choice, else the one for new sessions, else
none. With agents and teams off, a plain new session, where there is
nothing to pick, follows it, and in a project that follows a workflow, by
its own choice or by the default, the palette's line of defaults starts the
project's workflow. Its new session then offers every workflow, the
project's first, marked as the project's workflow or as the default, beside
the harnesses to run alone, and Change picks another. With agents and teams
on, the project's workflow is ignored: the line starts the harness alone and
offers no workflow. In a project that follows none the palette offers no workflows,
whatever other projects chose, and with one harness installed and no
account to pick its line has nothing to change. A harness picked anywhere
starts alone. A
session under a workflow starts on the workflow's orchestrator, its harness
and its model, told the workflow's instructions, and keeps the workflow as
it was for as long as it runs, whatever changes in the settings. Resumed,
it takes the workflow of the same name as the settings have it then; an
in-Chord one the window takes up again after a reload, its harness still
running, goes on with the copy its run was started on. Where
that workflow was deleted it follows the copy it kept, which its header
says; where that copy no longer reads either, the session does not start,
its header says it waits for the user's choice, and the user is asked
whether to resume it without a workflow. A session another session started follows
none. How a workflow's session directs the others is in
[orchestrator](../orchestrator.md).

A project's choices are kept with the settings, by project path.

## Teams

A team names who leads, who plans, who builds, the other agents the lead
may call and the approvals their work needs, as [teams](../teams.md)
describes. The settings file keeps them in `teams`, a list in the order the
user keeps them, beside `workflows`.

A team is a name, a few words of 40 characters at most with no quotation
marks and nothing unprintable, and unique among the teams ignoring case, of
which there are 16 at most; optionally `lead`, with `agent` (an agent's
title, optional) and `models` (each a harness and a model's name, 16 at
most, optional); optionally `plan` and `build`, each naming one of its
members by title, where leaving either out means the lead does that step;
`members`, from 1 to 16, each an agent's title once, with `models`, each a
harness and a model's name, 16 at most; and `gates`, the approvals, 16 at most, each
naming one of its members in `who`, `plan` or `change` in `when`, and
optionally `touches`, from 1 to 16 globs relative to the project of 200
characters at most, with no part that is empty, `.` or `..`, and no
backtick or unprintable character. One member approves the plan or the
change once at most. Neither `build` nor a lead with no `build` may name
an agent that only reads; this is checked when the team is saved, against
the agents as they are then, so a team whose agent later comes to only
read stays in use until it is next changed. Starting a fresh lead with the
team applies `lead.agent` (its description, effort and reading-only rule)
and the first model in `lead.models` for the session's harness (or the
lead agent's model when `lead.models` is empty) as the starting model,
unless the start names a model. A new session the user starts in the
window and gives a team before its first message starts on the team's
model and effort where the team gives them, in place of those last
chosen, unless the user picked a model or an effort for that session;
where the team gives none, it starts on those last chosen. Taking the team
off, or picking another, before the first message goes back to the model
last chosen. The lead's model is only a starting choice: the user may
change it afterwards, and resuming the lead does not reset it. A lead whose agent only reads, on a team that names no builder,
stays reading only and is told to leave the change to the user. A team
does not set how many sessions of a member run at once: Chord runs three.
It may set `rounds`, how many times each of its approvers may ask for changes
before the approval waits for the user, and an approval may set its own `rounds` in place
of the team's; each is a whole number from 1 to 10, and where neither is
set an approval has 3. A change or the editor that sets another value is
refused. A value in the file that is not a whole number from 1 to 10 sets
no team aside: it is kept as written and not used. A `count` in the file,
and any unknown field inside `lead` such as an earlier single harness and
model, is kept as written and not used too. A version of Chord from before
rounds keeps both fields as written, also when the team is changed there,
and gives every approval 3. A run takes each approval's rounds when it begins and
keeps them, so a version from before reads a run begun with other rounds
by them.

A team written before `plan` and `build` existed is carried over on read,
with nothing written to the file until the first save: `startOnly` missing
or true sets `build` to the first member whose agent may change files (if
any), and `startOnly: false` leaves `build` to the lead. When written to
the file, a team with no `build` carries `startOnly: false` beside its
fields so an earlier version of Chord lets the lead change files too. A
team synced through the Chord account is read and written the same way,
so a team no one changed reads the same on machines running either
version and is not sent again after an upgrade.

The [agents](#agents) tab lists the teams in use above the agents, each
as one line, such as "Developer builds, Reviewer approves", with the
model its lead starts on where it names one, and New team at the foot.
With no teams in use, the list offers the shipped teams to add, smallest
first, then Blank team, which opens an empty team. A team opens on one
screen: its name, then its flow top to bottom, Lead, Plan, Build and Hand
over, then the agents it can also call. Lead picks the agent the lead runs
as, or No agent for a plain session, and its starting model. Plan and
Build each pick the lead or one agent, with that agent's model, and an
agent picked joins the team; Build lists the agents that only read but
they cannot be picked. Picking a model sets that one model in place of
the list. Each approval stands under the step whose result it approves:
under Plan the approvals of the plan, under Build those of the change,
each added there and naming who approves, then its rounds, with its menu
holding the paths it waits on and Remove approval. An approval's rounds
read in a muted weight while they are the team's; their menu offers As the
team, which follows the team's, then 1 to 10 rounds, which the approval
keeps whatever the team's are. Under the flow, Review rounds sets the
team's, 3 written as none. Picking who approves lists the agents
that only read first, and puts the agent picked on the team. The team's
agents that neither plan, build nor approve are under Can also call, with
Add at their end, and taken off the team there. An agent whose step goes
back to the lead, or whose approvals are removed, stays on the team under
Can also call. Save, or Enter in the name, keeps the team, Cancel leaves
it as it was, and Remove team is in the menu by a kept team's name. Back,
Cancel or Escape asks first whether to discard the changes, when there
are any.

Chord checks the team as it is edited. What it finds about who plans or
who builds shows under that step at once, such as a lead working as an
agent that only reads with Build left to the lead; the editor shows the
other rules the team breaks together, the name's first, from the first
Save on, and Save keeps nothing until none is left. An approver who also
plans or builds is allowed and gets a quiet note under that step, and so
does a team where no agent but the lead can change files, so the lead
builds; a glob that no file in the open projects matches yet gets one
under the team. None of them stops the save. Taking the agent that plans
or builds off the team, as a settings file or another tool may, leaves
that step to the lead. A team that a session in a run leads can be
changed: a run in progress starts the agents the team then has, and keeps
who leads, plans and builds and its approvals as it began, as
[teams](../teams.md#a-teams-run) says. The rest of the change applies to
runs begun after it. The first change writes every team in use to
the file as `teams`, and leaves its workflows as they were.

A fresh install has the three shipped teams: Solo with a review, Ship with
checks and Quick fix. A file with no `teams` is given its teams each time
it is read, and nothing of them is written to it: a team for each workflow
that reads, in order, then each shipped team whose name is free, while
there is room. A workflow equal, as it reads, to one Chord ships is given
none, since the shipped teams stand for it, so a file whose workflows were
never changed has only the shipped teams. Of a workflow:

- the work steps become one Developer, on every model they list, or any
  where one lists none;
- the review steps become one Reviewer, on the models they list in the
  same way, and approves the change;
- a workflow with no review gives a team with no approval;
- a workflow whose orchestrator delegates only sets `build` to Developer,
  and one with `startOnly: false` leaves `build` to the lead;
- how many times a review may send the work back becomes the team's
  `rounds`, one more than the review's limit, at most 10, and none where
  that is 3: a review with a limit of 3 runs 4 times before the user is
  asked, each one but a passing one a request for changes, and an approval with
  4 rounds waits for the user after its 4th request. Of several reviews the
  largest is taken. While the team is still the workflow's, Review rounds
  says where its number came from;
- the orchestrator's model and how many sessions a step ran at once are
  not carried over, since the lead is the session the user starts and a
  team uses Chord's own count;
- who agrees with a review and which step it goes back to are not kept,
  since a team has no order of steps.

A workflow whose team would break a rule, or whose name a team already
has, is given none, and stays in the workflows only. The workflows
themselves are read and written as they were, the default and the
projects' choices with them, so a version of Chord that knows no teams
goes on reading them. A file that has `teams`, an empty list among them, is
never given them again.

A team in the file that does not read or keep the rules is not used, and
is kept as written in its place in the list until a team of its name
replaces it. A field of a team, its lead, a member, an approval or a model that
this version does not know is kept as written.

## Setup

The Setup tab says what Chord found on the machine: Claude Code, Codex and Antigravity CLI under Harnesses, one of which Chord needs, and git under Source control, which worktrees and diffs need. Each is looked for on the login shell's PATH, the one a terminal would have, and asked for its version; a program that gives none within five seconds shows as Found. Every program the checks run is stopped after five seconds. A found harness is also looked at for the credentials its sign-in leaves. For Claude Code that is a variable that signs it in, such as an API key or a cloud provider's, its credentials file, the account its state file records, or on macOS the item it keeps in the keychain, of which only the presence is asked. For Codex it is the file its sign-in writes; Codex set to keep its sign-in elsewhere, such as the system's keyring, cannot be looked at, and its row says nothing about sign-in. For Antigravity CLI it is the variable that turns on the machine's Google Cloud credentials, a Gemini API key where its settings name the Gemini API, or on macOS the item its Google login keeps in the keychain; elsewhere, with neither variable, its row says nothing about sign-in. None of this starts a conversation, spends usage or reaches the network. On macOS git counts once the developer tools are installed, since until then the git the system ships only asks for them.

A found program shows its version, and a found harness Signed in or Not signed in. A harness that is not signed in shows the command that starts it, which asks for a sign-in on its first run. An Antigravity CLI older than [the oldest Chord's conversations need](../integrated.md#versions) says so where Signed in would stand, with a line to update it, and one that is also not signed in says to update it under the sign-in line; a session of it in a terminal starts all the same, and a session in Chord does not. A version that cannot be read is not held against it. A program that is not found shows Not found, its install command for the platform, which a button copies, and a link to its install guide; with no command for the platform it shows the guide alone. While one harness is found, the others' rows are quiet and open on Install. While none is, every row is open and the tab says to install Claude Code, Codex or Antigravity CLI and check again. When the login shell could not be read, or the checks could not be made, a program not found may be there all the same: the tab says so instead, and nothing is held back. Without git Chord still runs.

The tab reads the machine each time it is opened, and Check again reads it once more, asking the login shell for its PATH afresh, so a program installed since Chord started is found and sessions started after that find it too. Show welcome opens the welcome over the window. The palette has Check setup, which opens this tab, and Show welcome.

### Added harnesses

Under Harnesses and Source control, Added harnesses lists each manifest file in `~/.chord/harnesses`, a harness described in plain data rather than built in; [adding a harness by manifest](../manifests.md) says what a file holds. The group reads the folder each time the tab is opened and on Check again. With no file there it says how to add one and offers Show folder, which opens the folder in the file manager, made first where it is missing. A harness the running core offers from a file is listed here, not under Harnesses.

A file that reads shows the harness's name and program, the file's name, and a switch, off until you turn it on. Under them are the commands the switch approves: the commands a conversation, a new terminal session and a resume run, the arguments a start adds for a model, an effort, a mode and a first prompt, the version check, the sign-in commands, the hooks file it writes in each project, and what its conversation sets in the environment, each shown only where the file gives it. A last line says whether it runs in Chord or in a terminal only, and whether Chord hears its turns end, so that workflows can use it. A harness that is on shows its version, Found where it gives none, or that its program is not on the PATH, with a line to install it or turn it off.

The switch approves the file as it was listed: one that changed since is refused, saying the file changed, and the list is read again. A switch approved through Chord takes effect at once unless a session uses the loaded adapter. While one does, the row says the change takes effect when its sessions end, and Chord applies it automatically then. Older daemons keep every switch pending until they restart. Changes to manifests or their switches made outside Chord wait until Chord starts again, including changes arriving through account sync. An edited file needs fresh approval; Settings asks the owner to check its commands before turning it on.

A file that does not read, or whose id a built-in harness or another file has, shows why in place of the commands, with the key the reason is about in code, and has no switch. One the running core still offers says On until Chord starts again, and that it is not loaded after that.

A file that is off and whose program is not on the PATH says Not on this machine, with a line to install the program and then Check again, and has no switch; the core refuses to turn it on as well. Its commands still show.

Each row has Remove at the end of its last line. It opens an ask in the row in place of the commands, saying the file is deleted on this machine, that one that is on is turned off, and that a running session keeps the adapter it started with. Cancel closes it; Remove deletes the file and drops its switch, where the file is as it was listed, and the list is read again. One that changed since is kept, saying the file changed. See [removing a file](../manifests.md#removing-a-file).

Where the files sync through the [Chord account](#chord-account), the ask says the file is deleted on this machine and on the account's other machines, naming how many, and that it is turned off on each, and its button says Remove everywhere. A file that arrived from another machine and is off says From and that machine's name after the file's name, and that it stays off here until you turn it on, after checking its commands. One the running core offers whose file a removal on another machine deleted shows only its name, Removed on and that machine's name, and On until Chord starts again, with no switch, commands or Remove. The note under the group says the files sync and arrive off on each machine. See [through the account](../manifests.md#through-the-account).

A file with a `version_pattern` whose program prints a version that does not match it, or whose version command fails, shows A different program in place of the version, saying the program found under that name is another one, is not started, and should be removed, renamed or put after the right one on the PATH. A program that does not start or does not finish its version command within five seconds is not found for the checks and is checked again the next time. A file that is off only has its program searched for on the PATH, and none of its commands is run.

The switches are kept in `~/.chord/harness-switches.json`, by the harness's id with a hash of the file's bytes, on each machine. The tab lists and switches only this machine's files; a remote machine's are turned on by editing that machine's file, as [on another machine](../manifests.md#on-another-machine) says.

### The welcome

The welcome is a small window of its own, fixed in size and centred, that stands in for the main window at the first launch on a machine. After a short pause the mark draws itself in the middle, moves up to its place, and the checks come in under it, the same rows as the Setup tab. The machine is read while the mark plays. With an agent found, Continue goes on to the main window, and the welcome is not shown at a launch after that. On macOS the welcome fades out as the main window fades in; elsewhere, and under reduced motion, one replaces the other at once. With no agent found, Continue is not there: the welcome says to install Claude Code, Codex or Antigravity CLI, and Check again reads the machine once more. When the checks could not tell, because the login shell could not be read or the checks failed, the welcome says so in a line and offers its way on all the same. Closing the welcome before it is gone through quits the app as Quit does, asking first when work would be lost. A machine that ran Chord before it had a welcome does not see it, but for the account's ask below.

At a later launch Chord looks for an agent on the PATH, without running one, before any window shows; the main window loads meanwhile, unseen. Finding one, it shows the main window. Finding none, it shows the welcome in the main window's place, headed Chord needs an agent, with the checks shown at once and no animation. The heading follows the checks: once Check again finds an agent it reads Welcome to Chord, and Continue goes on.

While the system asks for reduced motion, the mark is there at once in both the welcome and About, and the checks with it. Whether the welcome has been gone through is kept in `welcome.json` under `~/.chord`, apart from the settings.

#### The account's ask

In a build that shows the [Chord account](#chord-account), the welcome asks you to sign in until you either sign in or put it off once. The ask takes the place of the list of checks and of Continue. Under the heading, the agents found are named in one line, such as Claude Code is ready. What is missing or wants something done, an agent or git, has its row under that line, with Check again beneath the rows; what is well, and an agent missing while another is found, are left to the Setup tab. Under them is the ask: one sentence and two buttons of the same size, Not now and Sign in with GitHub, which are the way on. Not now opens Chord and is never asked again. With no agent found there is no ask and no way on, as without it, until Check again finds one.

Sign in with GitHub opens the browser, and the welcome says to finish there, with Cancel. Once you are signed in, the main window takes the welcome's place and goes on with the setting up a sign-in starts anywhere: the dialog to save the account key on the first machine, or to approve this machine on another. A sign-in cancelled, in the browser or with Cancel, comes back to the ask saying nothing changed; one that failed says why, and Sign in with GitHub reads Try again.

The ask is due until it is answered, which is kept beside the welcome in `welcome.json`, apart from whether the welcome was gone through. A machine that went through the welcome before the ask existed sees it once at a later launch that finds an agent: the main window shows, and once the keychain says the machine is signed out the welcome opens over it with the ask alone, headed New: a Chord account. Either button, or closing the window, puts it away for good. Signing in, from the ask or from Settings, answers it. A machine signed in already is never asked, nor one with no keychain Chord can use, nor one whose keychain could not be read. When the keychain does not answer within a few seconds of launch, the ask waits for a later launch. The welcome itself waits a few seconds for the account, and when it is not read by then the welcome is as without the ask, with Continue, and the ask stays due. The welcome opened from Settings or the palette shows the checks alone, without the ask. In a build that does not show the account the welcome is as described above and never opens for the ask.

### About

About is a small window of its own over the main window, with the mark, which draws itself after the same pause, the version, and a link to the project's page. The button beside the version copies it with the commit it was built from, the system with its version, and the processor, as `Chord 1.0.0 (130ca02e), macOS 27.2, arm64`, for an issue. On macOS About opens from the app menu, and on Windows and Linux from the menu button at the start of the sessions pane's header. <kbd>Esc</kbd> closes it.

## Chord account

The Chord account is optional and signed in with GitHub through the browser. It keeps the look (the theme, palette, fonts, background and custom styles) and the agents and preferences (agents, teams, workflows, settings, hooks, key chords, which plugins are on and the harness manifest files, each arriving off) the same on every machine signed in to it. A switch turns each of the two off for a machine. The [hints](#notifications) shown and their switch follow the account whatever those say. What syncs is encrypted on the machine before it is sent.

The account shows only in a development build, a beta build and a build made with `VITE_CHORD_ACCOUNT=1`. In any other build there is no mark, no tab and no way to sign in, and the app does not follow the account. The welcome asks you to sign in once; see [the account's ask](#the-accounts-ask). A machine that went through the welcome before opens it again for the ask only in a build made with `VITE_CHORD_ACCOUNT=1`, as beta builds are.

A machine syncs once it holds the account's keys. The first machine signed in to an account makes them by itself, along with the account key, and then opens a dialog to save that key: Show asks the system who is there first, and once shown the key can be copied or saved as a file. The dialog shows and saves only the key made here, and only until I have saved it, which it stays up for. The account key opens what syncs; it is needed only to add a machine when none of yours is at hand. The sign-in is kept in the system's keychain; on a machine with no keychain Chord can use, the tab says so and offers no sign-in. When the machine cannot reach the account to start syncing, it says so and tries again by itself.

The sign-in keeps itself fresh while Chord runs, and each refresh replaces it: the one before is refused from then on. On macOS, Chord does not reach the account from the moment the computer goes to sleep until someone is at it again, the short wakes macOS makes on its own with the display off included; going to sleep waits up to 20 seconds for a refresh under way to be saved. On Linux and Windows Chord is not told of sleep. Quitting waits up to 5 seconds on every system. A refresh that gets no answer is tried once more at once. Each refresh is written to `~/.chord/account/refreshes.jsonl` with its time and how it went, never with the sign-in itself; the log keeps roughly the last two thousand.

Signing in on a machine when the account already syncs elsewhere opens a dialog to set it up, which shows a code at once. Opened again later, it offers Get a code instead of asking for one by itself, since a code left unfinished counts as a try; one that could not be had says why, with Try again. The code works for 10 minutes; typed on a machine that is signed in, it brings the keys over, the dialog says it is joining, and closes by itself once joined. When joining keeps failing after the code was taken, the dialog says why, with Try again for a new code. A code that did not match, or ran out, leaves nothing shared, and Try again gets a new one. After three codes in an hour that did not join, the machine joins only with the account key until the time it names. In place of the code, Use your account key instead takes the key: one with a character wrong or missing is refused before anything is sent, and one that does not open the account says so. I have lost my key starts the account again from this machine after a question: the account key, every machine on it and everything synced are deleted from the account, while the account, its GitHub link and what each machine holds are kept, and this machine becomes the first one and is given a new key to save. A request declined on the other machine says so, also once that signed this one out, with Try again. Cancel ends the code; until the machine is set up, the mark says Not set up and the tab and the popover offer Set up and Sign out. When the account was started again on another machine, setting this one up again comes in a later version of Chord, and the tab offers Sign out.

A machine asking to join shows on every machine signed in: the mark says A machine asks to join and its popover opens on it, or once Chord is in front again when it was not. Opened by itself it does not take the keyboard: typing and Escape still reach the agent's terminal that has it, and a click in the popover gives its code field the keyboard, unless it selected the request's text. It shows the platform and Chord version of the machine asking and when it asked, and the same request stands at the top of the Chord account tab and in the row the machine is [added in](#adding-a-machine) on Your machines. While Settings is open the popover waits until it closes. The tab that is open stays open: unless it is one of those two, Your machines in the list of tabs says A machine asks to join under its name, and a click there goes to the request. Approve stays off until the six digits of the code are typed. One answer is sent at a time, and a held key or the second click of two sends nothing. The answer then shows in the same place: that it joined, under its name, or that the code did not match and nothing was shared. A machine turned away on another machine after Approve here, or whose request ran out after it, may have the account key, and the answer offers to make a new key. A request that runs out or is withdrawn while its code is being typed says so there too. It says when the machine joined only when the window saw it join. Not me turns the request away and says someone else signed in to your GitHub account, with Open GitHub for its security settings; when that machine could have seen the account key, it offers to make a new key.

The Chord account tab holds the account key, hidden until Show, which asks the system who is there first. On Linux the system is polkit, which a package install sets up; where it cannot ask, as when Chord runs from the AppImage, Chord asks in place for your computer password, the one you sign in with, and the system checks it. A wrong password asks again, the third ends the ask with the system refusing for a while, and Cancel or Escape keeps the key hidden. What the system says while it checks, such as to place a finger on the reader, shows under the field. Only a wrong password counts toward those three. When the system cannot check the password at all, as where the login service's PAM file is missing or logins are shut for the system starting or stopping, Chord says so and names what to look at, and counts nothing; many such answers in a row end the ask too. The dialog to save the first key asks the same way. Copy and Save as a file ask again only when the last answer is a minute old or more. Shown, it has Copy and Hide and hides itself after a minute or when Settings closes. A key copied is marked on macOS for clipboard history to leave out, and is taken off the clipboard as the key hides, if it is still there. Make a new key asks first: the key you saved stops working at once, your machines stay signed in, and a machine you removed can still read what it had already downloaded. It then lists the machines the new key goes to, this one first, each with when it was added, and the machines left out and why: removed from your account, with a note when this machine can't verify the removal, a certificate that does not verify, or taken out from the list, which removes the machine and can be undone with Put back until the key is made. When the machines change while the list is open, nothing is made and the list shows again. While the account's server leaves out a removal one of your machines holds, no new key is made and Chord says so. On a machine that was itself removed, Chord says to sign out and sign in again instead. Once made, the new key is shown with Copy and Save as a file until I have saved it.

The Chord account tab stands apart at the foot of the Settings sidebar, under a rule, with the account's picture, or a person in outline signed out, beside two lines: Chord account, and under it the GitHub login, or Sign in signed out. The number of changes waiting for a yes shows at its end. In a window too short for every tab, the tabs above it scroll and it stays in place. The tab shows the account's GitHub name, or its login where it has none, with the login under it, and where the sync stands. Under that come the changes from other machines that wait for a yes, switches for what syncs, merged names and plugins offered by other machines. [Your machines](#your-machines) lists the account's computers and phones. A part last saved by a newer Chord is read only here, with Update Chord on its row. A machine that updates takes in what the older Chord on it passed over: once a new Chord has started, it reads from the account again each kind of record the older one did not know, and every kind when an older Chord read the account last. A custom style sheet over 96 KiB stays on the machine while the rest of the look syncs. Sign out asks first, and is refused while the account key exists only on this machine.

Sign out everywhere asks first in its row on the Chord account tab. Every machine on the account stops syncing until it is signed in again with GitHub; each keeps what it holds and its account key, so signing in again needs no approval. A phone has no sign-in of its own, so it is removed from the account, and comes back when it is added again. Once done, the tab and the mark say Sign in again, and the tab says whether the account was signed out everywhere from this machine or another, and when this machine's sign-in could not be removed from its keychain. A machine that another has removed signs nobody out: it says so, and that it must sign in again first. When no answer comes, the machine reads the account to tell whether it went through. When that gets no answer either, nothing changes on the machine, syncing goes on, and the question says so with Try again, which is safe to ask twice.

Your data, the tab's last group, exports and deletes the account. Export my data shows where the account's keys are held. It fetches every record the account stores, opens each on the machine, and writes one zip into the Downloads folder named for the day: the settings by field, opened with the account key, and what the server knows of the account in clear: the account and its machines, and the listings of the records, versions, transcripts and assets it keeps, with a README saying what each file holds. The row says how far it is, with Cancel, which leaves no file, and once done where the file went, with Show in Finder, Explorer or Files. Delete account opens a dialog over everything that says what goes and what stays and offers Export my data first; Delete account stays off until the GitHub login is typed. Deleting signs in through GitHub again in the browser, for this account, and then deletes at once, with no grace period: everything stored on the account is erased and every machine is signed out. This machine is signed out with the account key and every account record taken from its keychain, and its settings, sessions and notes stay as they are; the tab then says the account is deleted, and says so too when the keychain could not be cleared. A sign-in with a different GitHub account deletes nothing and says so, and makes no Chord account for a GitHub account that has none. Cancel or Escape while the browser waits ends the sign-in. Once past the sign-in the dialog says it is deleting and stays until the answer comes. A lost answer is settled as for signing out everywhere, and the dialog says when nothing changed here. Under the last group are links to the account's Terms and Privacy pages.

A change made on another machine to an agent, a team, a workflow, the hooks or the plugins waits for a yes before it is used here. Each waits as a row that Look opens to the change itself, with the answer to use it here and the answer to keep this machine's. An answered row says what was kept and offers Undo, which puts the change back to wait, until Settings closes. Once per new change, an offer over the session says what waits and from which machine. A theme, style sheet, agent, team, workflow or harness manifest that is gone from the account without a deletion this machine can check stays here and joins the same list, with Remove here too and Write it back. Remove here too asks in the row before removing the copy from this machine.

Signing in on a machine that has settings of its own, when the account has others, opens a dialog once: which settings go on, the account's or this machine's, and for each name both sides use for different things, which to keep, or both, with this machine's copy renamed after the machine. Each copy of an agent, team or workflow shows as a few lines: an agent's description, a workflow's starting model and steps, a team's lead, who plans and who builds, its members and its approvals. When those lines show every way the two copies differ, keeping the account's copy, or both, counts as approving the account's copy, so it is not asked about again until it changes. When a copy runs past the lines shown, or differs in something they leave out, such as an agent's model or whether it only reads, the account's copy waits for your approval with the other changes. So does the account's copy when keeping both could not rename this machine's. A new install where nobody has changed a setting takes the account's without the dialog, unless a style sheet, a plugin or a harness manifest on it differs from the account's.

The mark at the right end of the status bar is a person in outline signed out, the account's picture signed in, greyed while offline, and a plain disc until the app has read the keychain. It has words beside it only while sync is not happening or something waits: Offline, Sign in again, a count of changes to approve, Update to sync, Choose to sync, Not set up, Save your key, A machine asks to join. The count stays beside any other words until nothing waits. A turning ring shows while it syncs. Its popover names the account and where the sync stands, with the way out of a state that has one, and leads to the Chord account tab.

## Your machines

Signed out, the tab says what signing in is for and has Sign in with GitHub, which opens the browser; until it is done there Cancel ends it, and a sign-in that failed says why. Signed in, the first group shows this computer's name and version, Rename and **Use this machine from my others**. When it is on, you can keep this computer awake while a device is attached. Attached now shows when each connected, how many sessions it has open and Disconnect. See [opening the desktop](../remote.md#letting-other-machines-open-the-desktop).

Your other machines lists computers and phones. A green dot marks a reachable computer or a recently active phone. Each computer shows its platform and how many sessions are working or need you. A session with a question, a permission request or an unread answer counts once under needs you. A computer still connecting, asleep, offline, closed to others or due for an update shows its state. A version different from this computer's appears on the second line. Hover over the info button beside the name or focus it with Tab to see the version and status. When Chord cannot reach the relay, a line above the list says so and each row shows when the device was last seen. [Versions](../remote.md#versions) explains updates and restarts. To [open a project there](../remote.md#opening-a-project-there), pick the computer in the sessions pane.

[Rename](../remote.md#a-machines-name) changes the name across the account. Remove asks first. Cancel takes the focus and Escape returns to Remove. Confirming signs the device out and closes its connections. It keeps what it downloaded. This computer has no Remove. When a removal could not be signed, a line names the devices removed, says that other machines learn of it only through the account and offers to make a new account key.

### Adding a machine

A computer, A server and A phone each have a row that opens to its steps, one at a time. The rows stand in the list while it is empty, and under **Add a computer, server or phone…** once something is in it. Adding needs the account key: until it is saved, or while this machine is not set up, one row says so and leads there. While opening machines is off for the account, only a computer can be added, for its settings.

- A computer: install Chord on it, sign in there with the same GitHub account, and type the code it shows.
- A server: one command to copy [installs Chord there and signs it in](../remote.md#setting-up-a-server). It prints a page to open and two codes: the first goes on that page, the second is typed here.
- A phone: see [below](#adding-a-phone).

The machine then asks in the same row, in place of the steps, with its platform, its Chord version, the field for its code, Not me and Approve. The account does not say whether a machine is a server, so it asks in the row that is open, or else by its platform: Linux under A server, others under A computer. A row that asks opens by itself and stays open when another is opened; closed by hand, it says that a machine asks. The rows cannot be put away while one asks. A request never takes the keyboard, nor scrolls the tab while something is typed in it. How it ended stands above the rows until it is closed, and once the machine is in, the rows close and the list has it.

### Adding a phone

The steps under A phone begin with a QR code for the phone's camera. It downloads the [Android preview](phone.md#install) of this app's own version; where that version's release has no such file, it opens the list of releases.

Show code puts a QR code to scan with Chord on the phone in its place, and the same code as eight characters to type, with the time it has left. A code works for one phone and for 5 minutes, and Hide code, signing out or quitting Chord ends it sooner; closing Settings does not. The code only lets a phone ask to join: it gives no access by itself, and the phone needs no sign-in with GitHub. When the code ran out before a phone used it, the step says so and offers a new one, and it says so when the account's service takes no phones.

Once a phone has used the code, its request appears in the same row, in place of the steps, and near the top of Chord account, with the name and platform it gives and six digits, and the mark says A phone asks to join, as Your machines in the list of tabs does while another tab is open. The phone shows six digits too. Add it only when they are the same. Add asks the system who is there every time, or for your computer password where the system cannot ask, as showing the account key does, and then signs the phone's key and sends it the account's keys. Not me turns the phone away, also while the phone has yet to finish joining. How it went shows above the rows until it is closed. A phone that did not finish after Add, or was turned away after it, may have the account key, and the row then offers to make a new one.

A phone can open this machine only while it lets the account's other machines open it. Where that is off once the phone is added, the tab asks whether to turn it on, with what it allows, and Not now leaves it off. See [Letting other machines open the desktop](../remote.md#letting-other-machines-open-the-desktop).

A phone can be removed as a machine can. Removing a machine lists the phones it added, and those added by a machine no longer on the account, each with a box to remove it too; a phone not ticked stays. A phone runs no sessions of its own, so it is not among the machines to open.

## Harnesses

### Accounts

An account chooses a login for each harness. A login holds the harness’s credentials, configuration and conversation history. Accounts can share one harness’s login while using different logins for another. Sharing copies the directory value at the time it is chosen. Editing or removing either account leaves the other account’s directory unchanged.

Default uses the harness’s own directory, including an absolute directory set in its launch environment. Every setup has Default, and no saved account can take that name. A saved account uses at least one login that is not Default’s.

The Accounts section lists Default first and shows the login each harness uses. Edit opens a saved account in the same form as Add account. Each supported harness starts on Use Default’s login when adding an account. The selector offers each distinct login once, names the accounts using it, and offers Separate login. Only Separate login suggests a directory; editing that directory keeps the text while the name changes. Save stays disabled until at least one nondefault login is chosen, with the reason shown in the form. Cancel and Escape ask before discarding changed fields.

Saving a new directory affects new sessions. Running and past sessions keep their launch-directory choice and original account name for context. Default keeps no directory override; a named directory keeps its spelling. Resume uses that choice after an edit, rename or removal. Canonical folders identify equal logins without changing the directory passed to the harness. A folder recorded as existing and later missing stops resume with a useful error. A conversation without a saved login takes its account’s current choice on its first read; a missing directory on that first read keeps its previous resume behavior. Before an account changes, Chord captures the logins of older known conversations in one write. Conversations with no remaining transcript are left out because there is nothing to resume. An unreadable session store refuses the change.

Remove asks first. Projects naming the account follow the choice for every project; removing that global choice makes it Default. Remembered picks are cleared. Other accounts retain their directory values. No folder, credentials or conversation is deleted.

An explicit account choice requires either a directory for the harness or an intentional Default choice. A harness in neither place has no login chosen; an explicit start is refused and names the available accounts and Default. Sharing configuration and history does not sign in or copy files.

Naming an account does not log anything in. The directory is empty until
the harness has been run with it once: in a terminal, with
`CLAUDE_CONFIG_DIR` or `CODEX_HOME` set to the directory, or `HOME` for
Antigravity CLI, the harness asks for a login the first time and keeps it
there. Whatever of the harness's
global configuration the account should share, Claude Code's `CLAUDE.md`
and skills most of all, is copied or linked in by hand.

On macOS an Antigravity CLI account is a home of its own. Antigravity CLI
has no variable of its own that moves its folder, `.gemini`, so a session
under the account runs with `HOME` set to the account's directory, and its
login, settings and past conversations are all in `.gemini` under that
home. Under any home but the user's the login keychain is not found, so a
sign-in there keeps its login in a file in that folder and leaves the
user's own login as it was. A conversation in Chord is not started under an
account whose home has no login, since there is no terminal to ask for one
in; a session in a terminal asks for it there.

The commands the agent runs still run as the user's. Chord gives the
session a zsh startup folder of its own, through `ZDOTDIR`, whose `.zshenv`
sets `HOME` back to the user's home and `ZDOTDIR` back to what it was, then
reads the user's own startup files. Antigravity CLI runs each command in
`/bin/zsh`, whatever the user's shell, so a command has the user's home:
their git identity, `gh` login, SSH configuration, package managers'
settings and every other dotfile, as under Default. A command run in
Antigravity CLI's sandbox cannot write under the user's home, under an
account as under Default. Chord's tool server and hooks are told the user's home too, and
find Chord's files by it. What the account does not share with the user's
home:

- Antigravity CLI's own configuration: its settings, the allow rules and
  tool permission among them, and its MCP servers, hooks, agents, skills
  and plugins, all read from `.gemini` under the account's home. Chord
  writes its own hooks and tool server there once the account is signed
  in, and again as a session starts under it, as [hooks](../hooks.md)
  describes; anything else of the user's is
  copied or linked in by hand. Whether a folder is trusted is read from the
  user's own settings, as under Default.
- What Antigravity CLI starts other than through zsh. An MCP server or
  hook, the account's own or one a project's `.agents` folder names, runs
  with the account's home: one run through `npx` finds the account's empty
  npm cache, and one that calls `gh` finds no login.

Elsewhere Antigravity CLI runs on the login of the user's own home whatever
account a project is on, since no run has shown where a second login goes
there. It takes no directory in an account, and the tab says so under the
list.

### Which account

Choose one account for every project. Expand By project to give a project
an account of its own, including Default. A new
session runs under its project's account, unless another is picked for it;
in a project that names none, the account last picked there is the one a
new session starts under, as [sessions](sessions.md#accounts) describes. Under an
account it starts with the harness's directory set to the account's, its
past sessions are read from there, and the tools the hooks bring are
registered there too, as [hooks](../hooks.md) describes; an account with no
directory for the harness runs it on the harness's own. What a project's row
shows, and how one session can go another way, is in
[sessions](sessions.md#accounts).

On a remote project the directories are on the remote machine, spelled
with `~` for its home; the accounts themselves are kept with the settings
of the machine the window runs on. A new session there starts under an
account only where the account's folder for the harness is on that
machine, since the harness would find no login and no folder it trusts
without it. A session whose start named no account, and would run under
one whose folder is not there, runs under the project's account where the
machine has its folder, else under Default. Its row says the account it
started under and why, and a model or Codex profile the account it runs
under does not have is left out. A start that named the account, picked
in the palette or given to the [start tool](../orchestrator.md#the-tools),
fails with a line saying the account's folder is not on that machine and
naming the accounts that are, and an account picked in the palette is kept
as the project's pick only once the start goes on. A machine running an
older Chord cannot be asked, and the session starts under the account it
was given.

In the settings file an account keeps nondefault paths under `directories`, by harness id. Intentional Default choices are listed in the additive `own` field on that account. A harness in neither place has no choice. Empty directory strings are never written. Claude Code’s and Codex’s nondefault paths also have `claude` and `codex` mirrors for older readers; a Default choice has no mirror. An unchosen harness keeps the older null mirror.

```json
"Work": {
  "directories": { "claude-code": "~/.claude-work" },
  "own": ["codex"],
  "claude": "~/.claude-work"
}
```

Equal nondefault directory values share a login. A directory can be changed by hand, or removed and its harness listed in `own` to choose Default. Removing it from both leaves the harness unchosen. Unknown harness entries and account fields survive a save and rename.

Beta.27 reads these accounts and their global choice. It preserves `own` when it rewrites settings, and a start inheriting an account with no directory for a harness uses that harness’s own login. It still labels and counts limits by account and cannot edit accounts. The saved session login is an additive session-store field preserved by its reader and writer. Captured beta.27 round trips cover both named directories and Default’s absent override.

Harness-account directory choices sync as one change that waits for your approval, and the receiving machine applies them only after it. Paths are interpreted on that machine; `~` names its home. Credentials, configuration and conversations are not copied with those choices. Project overrides and the global account choice stay on the machine. An older or unreachable remote machine uses the account directory without saved-login support, and does not hold up another machine’s history or account edits. An unreadable session store allows a start under the supplied directory but prevents account edits on that machine.

### Command review

A permission reviewer is a model that is asked whether an action an agent wants to take may go ahead. Besides the models of a signed-in harness, it can be a model behind an HTTP endpoint, on this machine or elsewhere, or a program of your own, called a bridge. In Settings, open Harnesses and go to Command review, below Accounts and Which account. It applies to [added harnesses in Auto](../integrated.md#the-reviewer-in-auto). The machine menu appears when an open remote project gives you a choice. Each machine supplies its own list. Expand Your own endpoints and bridges to manage services.

Under Endpoints and bridges, choose Add and enter a name and kind. Give an endpoint its address and optional key, or a bridge its program, arguments and optional model argument. Enter one argument or model id per line. Edit lets you replace a saved key or remove it. The key never appears again.

The endpoints and bridges are entries of `reviewerServices` in `settings.json`, by an id of letters, digits and hyphens. The table holds 32 at most.

```json
{
  "reviewerServices": {
    "ollama": {
      "kind": "ollama",
      "name": "Ollama",
      "url": "http://127.0.0.1:11434"
    },
    "inference": {
      "kind": "openai",
      "name": "Inference server",
      "url": "https://inference.example.com/v1",
      "models": ["small-reviewer-2026-10-01"]
    },
    "own": {
      "kind": "bridge",
      "name": "My bridge",
      "program": "/usr/local/bin/review-bridge",
      "args": ["--quiet"],
      "modelArg": "--model",
      "models": ["small-reviewer"]
    }
  }
}
```

They belong to the machine and do not sync through the Chord account. A session on another machine is reviewed by that machine's own reviewers, and the same commands change them there.

#### Choosing a reviewer

When the rules can’t tell lists models by route and account. Other model lets you enter a model ID by hand. Ask me saves immediately. For a model, check the account, address or program and confirm with Use this model. Use Automatic confirms the local preference and any enabled hosted accounts. The line under the menu label explains who receives a command or why Chord asks you.

Ask me is the default. Chord asks you about commands the rules cannot
settle. Automatic chooses among exact models recommended on their particular
routes. Chord matches local Ollama models by service kind, model id and
digest. Rebuilding a model under the same tag invalidates that match.
Chord cannot verify where OpenCode runs a model, so even a profile with
only local models needs hosted permission. The recommendation expires
when the review policy or command rules change. No model is recommended
yet, so Automatic uses rules alone without a warning.

Automatic looks for a local model on the session's route first, then on
other local routes. Next it considers enabled hosted accounts, starting
with the session's account and continuing in the order you chose.
Within each group it prefers lower measured latency, then lower cost,
then orders by route, account and model id. The choice holds through
the turn while settings, logins and availability stay the same.
A reviewer waiting after a failure is unavailable. Reaching a hosted
quota stops the search for a hosted reviewer, even when the account
cannot list any models. A hosted timeout or unexplained failure also
stops the search until the pause ends. A local timeout leaves other
reviewers available. Chord skips a missing program, an unusable login
and any route without a current recommendation.

Hosted accounts start disabled. Open Hosted accounts for Automatic to enable
each login. Switching an account on or off leaves its row in place.
Use the arrows to change the order. Turning off or moving an account
does not wait for providers to list models. Chord checks the reviewer
in the background. You can turn an account off while Chord refreshes the
list or checks another login. A model at its limit leaves other models
on that account available. Enabling an account lets it receive the
[review request](../integrated.md#the-reviewer-in-auto), including the
command, paths and your latest request. The ordered list `reviewerHosted`
binds each permission to the route, account and a digest identifying the
login. Removing an account or changing the login removes its permission.
When Chord cannot check who is signed in, the switch stays on and the
account shows why it is not in use. You can still move it or turn it off
even when its route is missing. Check again retries a failed or uncertain check.

When you open Harnesses, Chord shows the last known choice and models for that machine while it checks again. This list survives a restart. It contains no credentials or login identities. You can browse it while waiting. Chord checks the current destination and permissions before saving. A failed check leaves the last list visible with status Unknown.
When the permissions have changed elsewhere, Chord shows the current list
and waits for you to choose again.
When Chord cannot confirm a change, the switches say Unknown until a
refresh succeeds.
The choice and permissions stay on the machine that runs the session.

A pin works even without a recommendation. It authorizes only the chosen
reviewer and leaves the list of hosted permissions alone. A pin takes
precedence over Automatic. Automatic sets `reviewerAutomatic` to true and
`reviewer` to null. A version that knows only pins uses rules alone.
When it rewrites the settings without a pin, the missing `reviewer`
keeps the choice at Ask me. An unreadable pin also means Ask me.
Deleting `settings.json` while a window is open resets Automatic to Ask me
when the window restores the settings.

A pin in `reviewer` names a `route`, an `account` and an exact `model`.
A harness route uses the harness id. A null account means the harness's
own login. You can enter a model id even when discovery does not list it.

For an endpoint or bridge the route is `service:` followed by the entry's
id, such as `service:ollama`. Its account is null. The pin also holds
the `binding` returned with the route. This digest identifies the kind,
address and key of an endpoint or the program, `args` and `modelArg` of a
bridge. Changing these or removing the entry leaves the pin in place
and stops reviews until you choose again. Changing the display name or
the list of models leaves the binding intact.

#### Endpoints

`ollama` is a server with Ollama's own API, and its `url` is the server's address. `openai` is a server with OpenAI's chat completions, and its `url` is the address up to `/chat/completions`, usually ending in `/v1`. The address holds no login, query or fragment.

Chord asks the server for its models. A server that lists none, or not all, has them named in `models`; a model that is in neither list can still be chosen. Choose the id the server answers with. Some servers take a short name and answer with a dated one, and that is refused as another model.

Plain http is for this machine only, by `localhost` or a loopback address. `"plainHttp": true` in an entry lets it go to another host, where anyone on the way can read the review and the key, and can change the verdict. Redirects are not followed.

A key is given through the commands and is kept in the system keychain, with the scheme, host and port it was given for. The settings hold only the name of the keychain item, in `key` for the app's and `remoteKey` for that of a daemon or `chord-remote`. A new key is a new item, and the old one is deleted once the settings are saved. If the keychain does not delete it, the change stands and the error names the item that is left, for you to delete by hand. The key is sent to that address and no other: once `url` names another, the endpoint counts as signed out until the key is given again. A key written into the settings by hand is not used: the entry is refused, and stays in the file as written, but what it holds is not shown or sent to a window or another machine. The app and a daemon or `chord-remote` on the same machine keep their keys apart, so an endpoint used by both has its key given in each, and counts as signed out where it was not. Each also deletes only its own: removing the key or the endpoint in one leaves the other's key in the keychain, so remove the key in both before removing the endpoint. Where the keychain cannot be used, as in a remote login with no desktop, `chord-remote` keeps the key in a file under `~/.chord` that only you can read.

An answer counts only when it is whole: status 200 with a JSON body that holds no `error`, one message from the assistant, and `stop` as the reason it ended. The body of an `openai` endpoint also says `chat.completion` as its `object`, and that of an `ollama` one that it is `done`. Where any of this is missing, the answer is `malformed`.

Chord asks Ollama to turn off thinking for reviews so the model has time to answer. Chord reads only the answer and ignores any separate thinking. The output limit is 1,024 tokens. A model that spends them before finishing its answer gives a `malformed` reply.

An answer to a part of the question could allow what the model never saw, so a question that does not fit must be refused, not cut. Chord asks Ollama for a context of 8,192 tokens, which holds the longest question and its answer, and tells it to refuse one that does not fit. Ollama does so from version 0.12.6 on; an earlier one may cut it, so use a model with a context of at least 8,192 tokens there. An `openai` endpoint has no such setting: the server itself has to refuse a prompt longer than its context, and be started with room for 8,192 tokens. Do not use one that cuts or shifts the prompt. Where the server says how many tokens it read, and they are fewer than the question can have or leave no room in Ollama's context, the answer is `malformed`.

#### What counts as local

A model counts as local only where Chord has established that it runs on this machine: the endpoint is an `ollama` one on a loopback address, nothing but Ollama itself listens on that port, and Ollama does not say, in any entry it lists for the model, that it hands it on to a server elsewhere. A proxy on a loopback address is not enough. Every `openai` endpoint and every bridge counts as hosted, also where it is on this machine, since nothing tells where its models run.

#### A bridge

A bridge is a program that takes a review to whatever Chord does not speak to. `program` is its absolute path. It is started with `args` as they are written, then `modelArg` where there is one, then the model, with no shell and nothing filled in, in an empty folder. It gets one JSON object on its standard input:

| Field             | What it holds                                     |
| ----------------- | ------------------------------------------------- |
| `version`         | `1`                                               |
| `model`           | The model to ask                                  |
| `policy`          | The instructions for the reviewer, as text        |
| `input`           | What to review, as JSON                           |
| `schema`          | The JSON schema the answer has to match           |
| `maxOutputTokens` | The most the model may write, in tokens           |
| `timeoutMs`       | How long is left before the review is given up on |

It writes one JSON object of 8,192 bytes at most on its standard output, and nothing else, and ends with exit code 0:

| Field    | What it holds                                                                       |
| -------- | ----------------------------------------------------------------------------------- |
| `model`  | The model that answered                                                             |
| `answer` | The answer as JSON                                                                  |
| `text`   | In place of `answer`, the model's words, which hold the answer as one JSON document |
| `usage`  | What the review used, as JSON, where known                                          |
| `error`  | In place of all of these, one of the [failures](#when-a-reviewer-does-not-answer)   |

What it writes on its standard error is dropped. At the deadline, and when it ends, everything it started is ended with it. On macOS and Linux a process that starts a session of its own, clears its environment and outlives the process that started it can be missed.

A bridge is not started from the folder of a project Chord knows, nor when an argument, `modelArg` or the model is the path of a file in one, and on Windows not through a batch file.

#### When a reviewer does not answer

A review without an answer says which of these it was, and you are asked instead:

| Failure        | What happened                                                              |
| -------------- | -------------------------------------------------------------------------- |
| `offline`      | Nothing answers at the address, or the server is not serving               |
| `signedOut`    | The key is missing, was refused, or was given for another address          |
| `unknownModel` | The reviewer does not have the model                                       |
| `anotherModel` | Another model than the chosen one answered                                 |
| `changed`      | The endpoint or bridge is not what it was when it was chosen; choose again |
| `timedOut`     | There was no answer in time                                                |
| `malformed`    | The answer is not in the shape asked for, or is too long                   |
| `limited`      | A rate or a quota is used up                                               |
| `unavailable`  | Anything else, which the reason tells, such as a keychain that is locked   |

The reason is in Chord's words. It never quotes what a server or a bridge wrote, nor a key.

In a conversation Chord then [leaves the reviewer alone](../integrated.md#the-reviewer-in-auto) for a while. Choosing a reviewer, the same one included, or changing an endpoint or a bridge has it tried again at once.

## Plugins

Sources of plugins, each a git repository or a directory on this machine, with
the plugins each names, what each plugin is for and how it is faring, and a
switch per plugin. Check for updates, at the top, asks every fetched source at
once. The sources Chord knows are listed from the first launch with
every plugin off, and turning one on fetches its source first. A source of
your own goes in behind Add a source, in a card under them; with no
sources at all, that card says so. What adding, enabling,
checking and updating do is in [plugins](../plugins.md).

## Keys

The whole shortcut table, with two presets and room for your own. A shortcut
that differs from its preset shows Reset beside it, and Reset all shortcuts at
the end of the tab puts the default preset back. What the app may claim and why
is in [focus](../focus-model.md).

A shortcut of two steps reads as both, Ctrl+X S, or ⌃X S on macOS. Clicking
a shortcut and pressing a chord binds it at once; a second key pressed
within a second and a half makes the two one shortcut. Meanwhile the
shortcut reads as its first step, then…, and what is wrong with the first
step alone shows only once no second key came. Tab, Escape, and Cmd with W
or comma (Ctrl off macOS) are never a second step: they keep the single
chord, end the recording, and do what they always do. Which shortcuts are
refused, how one waits and where it begins is in
[focus](../focus-model.md#shortcuts-of-two-steps).

A table kept by an earlier version reads as it did, with Send waiting
messages now on its default. Where that table already gives Ctrl+X to
another action, on Windows and Linux, Send waiting messages now takes
Ctrl+Alt+X S instead, and Reset gives it Ctrl+X S once the other action has
moved. A version from before shortcuts of two steps runs on the same table:
it reads every chord of one step, and sets a shortcut of two steps aside,
keeping it as it is and using its default for that action until a shortcut
is picked for it there.

## Notifications

Two switches for a session that starts waiting for you, or a question that
waits on you, while the window is in the background, as
[sessions](sessions.md) describes. System notifications are on to begin
with: the system shows the project and the session, and what it waits on or
asks. The chime is off to begin with: a short,
quiet tone, played once as it is turned on. Each is kept with the rest of
the settings.

A third switch, Hints, is for the lines Chord shows now and then about
something it can do, as [hints](sessions.md#hints) describes. It is on to
begin with, and it is one switch for all your devices: the account keeps it,
with which hints were shown. Without an account the machine keeps both. When
you sign in the two are joined and nothing is asked: a hint shown on either
side stays shown, and hints turned off on either side stay off. This syncs
on every machine signed in to the account, also one where Agents and
preferences is off. Two devices that are offline, or that show the same hint
in the same moment, can both show it.

## An agent changing them

An agent can read the settings and ask to change them, with tools Chord offers it alongside the others in [hooks](../hooks.md). They are for
when the user asks the agent for a change to Chord itself, a darker
appearance or a shortcut of their own, and the agent is told so.

Reading answers at once, with every setting, what it takes, and the shortcut
of every action. A shortcut of two steps is written with a space between
them, its first step naming its modifier, as `ctrl+x s`. A change names only what should change, and the agent may
give a reason in the user's terms. It is checked whole before the user
sees it: a value a setting does not take, an action that does not exist, a
shortcut two actions would share or one the agent's terminal needs, and the
agent is told why without the user being troubled. The agent hooks, the
plugins, the accounts, which workflow a project follows, how long past
sessions stay listed, how long a project stays active, whether every
start of a session is asked about, whether notes are kept, whether list tools are offered, whether agents
and teams are offered, the notifications, the chime and hints are refused
outright, as the user's to change. Compact mode is a matter of how the
window looks, as the look is, and the agent may ask for it.

A change that will do is put to the user over the window, where a
session's question to start another stands when it is not docked (see
[the orchestrator](../orchestrator.md#what-the-user-is-asked)), and never in a
dock. It waits while a question to start a session or for another round of
review is up, docked or not, so only one question is up at a time. It says
who is asking, the reason, and each setting from what it is to what it
would be, with Allow and Don't allow.
Nothing changes unless they allow it, and the agent waits for the answer,
which says which it was. An agent gives up on a call after a while, Codex
after a minute, so one the user has not answered within forty seconds is
answered then that the change is still in front of them, or waits its turn
behind another, and is made only if they allow it: the question stays, and
the agent reads the settings to see whether it was made. The same change
asked for again by the same session meanwhile is refused rather than put to
the user twice. A change the user allows can be undone, from a
word where the question was, for twenty seconds; undoing puts back only the
settings that change moved. Changes asked at once are put one after
another, each read against the settings as they are by the time it comes
up.

An agent can add a workflow, replace the one of the same name, delete one,
and name the workflow new sessions start with, or none. It reads the
workflows with the other settings, as they are stored, with what each
field takes. A workflow it writes is checked whole against the rules under
[workflows](#workflows) and read strictly, so a field the shape does not have
is refused. The user is shown the workflow as one line each from and to: the
orchestrator's model and then each step with its models, when a review
passes the work and its limits. The agent also reads the workflows the file
holds but cannot use, each with the rule it breaks and as it is written, and
writing a workflow under one's name mends it: it takes that one's place, with
the default and the project choices that named it. Deleting one also shows each project that
chose it and would follow the default again. The change is planned again
when the user allows it, against the workflows as they are by then, so
edits made in the settings meanwhile stay; if what it would do has changed
since it was shown, the user is asked again about what it now does. If it
cannot be kept the agent is told so and nothing changes. Undoing puts back what the change touched: the workflow
written as it was, or away if it was new, one deleted where it stood with
the projects that chose it, and the default.

An agent can also save a theme of the user's own, for a look the palettes
do not give, and switch to it in the same step. The theme is checked the
way the file is, and for being readable: the ink needs a contrast of 4.5 to
1 against the surface and the background in either appearance, and the
accent 3 to 1 against the surface, or the agent is told the ratio that fell
short. The user sees the theme as a small card on its ground for each
appearance before allowing it, and undoing takes the theme away again with
the palette it replaced.

An agent can give the palette in use a [background](#background), or the
palette the same change switches to, or take it away, and can save one
with a theme. It writes the colours as hues and how much colour each has,
with the harmony, the strength and the grain, and the window works out how
light it paints. The user sees the palette's cards standing on the
background before allowing it, and undoing puts back the one it replaced.
A theme saved again without a background keeps the one it had.

An agent can write the stylesheet too, for a change the settings and a
theme cannot make. It replaces the sheet whole, is held to the same rules
before the user is troubled, and is shown to the user as the sheet itself;
allowing it writes it and turns custom styles on. Undo puts back the sheet
it replaced. The agent reads the sheet there with the other settings, and
is told to aim at the stable parts named in the section above.

An agent can add a harness manifest, or change one, when the user asks for
that harness. It gives the manifest's keys, and Chord writes them as the
TOML file, under a first line saying an agent added or changed it on that
day and the user allowed it, and reads that text with the same loader the
Setup tab reads the folder with. A file the loader refuses, an id a
built-in harness has, a manifest larger than a manifest needs, or a call
that asks for the harness turned on is refused before the user is
troubled. A new file is only written where no file has its name; a file
already there is changed only when the call names it and it is a plain
file in the folder, not a link, and a change that leaves it as it is is
refused. The user is shown the product, the program
and where the file goes, then the commands a session runs, in Chord, in a
terminal and resumed, first and largest, and then the whole file. A change
shows each command it moves as it was, struck, over what it will be,
below them any other line the Setup tab lists for the harness that the
change moves, such as its mode, sign-in or environment, and the file with
the lines it takes out and puts in marked where they stand.
Allowing it writes the file as it was shown, and only over the file as it
was when it was shown. A new file is off, and a changed one goes off as any
change to a file does; turning it on is the user's own step in the Setup
tab. Turning it on makes it available at once unless a session uses an earlier version. Undoing removes a file added,
with any switch the user gave it meanwhile, or puts back the one a change
replaced, while the file is still as it was written. A file put back is on
again if it was on before the change, since its switch still holds those
bytes.

The settings an agent changes are those of the machine the window runs
on, whichever machine the agent runs on.

## Where they are kept

The appearance, the look, compact mode, word wrap, the palette, the fonts, the shortcuts, the answer
on hooks, the accounts, your own agents, the workflows and the projects' choices among them, the teams,
how long past sessions stay listed, how long a project stays active, what
new sessions start on, the notes, list tools and agents switches, the notifications, the hints shown and their switch, your own themes, the backgrounds and the cards' shares are kept for the machine, in `settings.json` under `~/.chord`, and every
window on the machine follows the same file.
The window reads it at start and hears of every change to it, whether made
in the settings, by another window, or by an edit to the file itself, which
reaches an open window at once. A value in the file that the app does not
know is passed over and the default stands for it in the window, and the file
keeps it as written until that setting is chosen. A field that is not a
setting at all is kept in the file as written and not shown. So is a key that
the app does not know inside a setting it does, such as one a newer version
wrote in an account or a shortcut: every save keeps it, until the account or
the shortcut it belongs to is taken away.

The keys, the hooks, the accounts, the themes, the backgrounds, the cards' shares, the workflows, what each harness's new
sessions start on and the harnesses whose sessions run integrated are read one
entry at a time. An entry that does not read, a shortcut that is not a key, a
choice that is neither on nor off, an account with a directory that is not a
path, a theme with a colour that is not hex, a background with a colour past the
rim of the pad, a workflow that breaks a rule, is
not used and costs nothing else. The file keeps it as written through every
save, until a change names that entry again or replaces the whole setting it
belongs to. A choice that names such an entry is kept with it: the palette
naming a theme that is not used, or the account every project uses naming an
account that is not used. The window shows the default in its place, and the
file keeps the choice until another is made. The tab of the setting says
which entry is not used and the rule it breaks: the keys tab for a shortcut, sessions
for a hook choice, accounts for an account, the colour section of
appearance for a theme or the palette, and its background section for a
background. A value that is not used is named in
the section of its setting. Workflows say so in their own tab, as
[workflows](#workflows) describes. A setting that is not the shape it should
be at all is kept whole in the same way.
Your own agents are read one at a time: one that breaks a rule is not
used, and the file keeps it as written, in its place in the list, until a
change names an agent of its title. The agents tab says which one it is and
why. A list that is not a list is kept whole until a change sets the agents
again.

A read finds the file in one of three states: there is none, it is whole, or
it is there and cannot be read, because it is empty, cut short or not
settings at all, or because the app is not allowed to read it. A file that is
not there is the defaults, and the window hands over the copy it keeps. A file
that is not readable is not the defaults: the window keeps the settings it
has, hands nothing over, and takes the file once a whole one is announced. A
whole file is announced when it differs from what was last announced, and also
when the look before it found the file unreadable, so the same content written
again after the file was emptied still reaches the window. The window's first
read is passed over only when it has already taken settings that are as new
or newer, from news or from the answer to a change of its own. News that
arrives while a change of its own is on its way is not taken then; it is kept,
and taken if that change is refused.

Some editors save by moving the old file aside and writing a new one, and
restoring a copy by removing the file and copying the other in does the same,
so the file is missing for a moment. A file that was there and is found
missing is looked at again a quarter of a second later, and only if it is
still missing is every window told it is gone. A window that hears this, or
that finds no file at start, hands over the settings it holds, with the
entries it knows the file held and did not use. The hand-over is read a setting
at a time, the way a file is, so a value the app does not accept is set aside
and kept as written in the file while the rest is handed over. The hand-over is
written only if the file is still missing when it is about to be written, and
it is put in place in a way that never replaces a file; a file that is there
by then is what stands, and the window takes it. Changes made in the window before its
first read is answered, or while it hands over, wait, and are laid over what
the read or the hand-over left. Once the windows are told the file
is gone, a change that is not a hand-over is refused until a hand-over has
been written or the file is back, so nothing is laid over the defaults in its
place.

A change builds on the file as it is. If the file is not readable, or is
missing after it was there, the save looks again a few times, forty
milliseconds apart, since whatever writes a file by emptying or moving it
first is usually done within moments. If the file is whole by then, the change
is laid over it. If it is still not readable, nothing is written, the file is
left as it is, and the change is refused with a reason that says what is
wrong and where the file is: that it is empty or not valid settings and needs
mending, or that the app is not allowed to read it. A hand edit under way is
never written over with the defaults. A change that still finds the file gone
is refused as well, and the windows are told it is gone. Just before the new
text is moved into place the file is looked at again, and a file that was
edited since it was read is read again and the change laid over it, so a hand
edit saved during a write is kept.

A refused change is shown over the window, wherever it was made, with the
reason, until another change is kept or it is dismissed. The window goes back
to what is stored and says which it shows: the file when it can be read, and
otherwise the last settings that could be read from it. A change an agent
asked for waits for this, and the agent is told which of the settings it asked
for were saved and which were not, with the reason. Turning custom styles off
from the app's menu shows a failure in a dialog.

The app writes the file whole: the text goes to a new temporary file beside
it, any temporary file left there by an earlier run being removed first, so
the settings file is never written into in place. The text is flushed to disk
and is moved over the settings file, or put in its place when there is none,
so anything reading the file, the app's own watcher included, finds the old
settings or the new.
A settings file that is a link stays a link: the write goes to the file it
points at.

The window keeps a copy of its own as well, so the first frame of a start is
painted as the last one was before the file has been read. On a machine
without the file, that copy is what the file is first written from.

The plugins keep their own record, described in [plugins](../plugins.md). A
window on a remote machine's project still follows the settings, look and
Chord account of the machine the window runs on, and the remote machine takes the
[notes](#keep-notes), [list tools](#let-claude-code-list-its-steps) and [agents](#agents-and-teams) switches from it.

## An install from before Chord

Chord was called Agent Workbench before 1.0, and kept its files in `~/.agent-workbench`. The first time Chord starts on a machine that has that folder, before anything reads it, it moves it to `~/.chord` and leaves a link at the old path, so a path to it written into a file Chord does not own still leads there. A folder that is itself a link, to dotfiles for instance, moves as a link. A `~/.chord` that is there before the move was made by something that ran first, so the old folder's files are the user's: what `~/.chord` holds is added to the old folder before it moves, and where both hold a file the old folder's is the one in use and the other is kept in `~/.chord/kept-from-before`. Until the folder has moved, Chord and its daemon use the old one. A move that cannot be made, a file held open on Windows for instance, leaves the files where they were: Chord says so in a dialog, goes on using the old folder, and tries again at the next start.

The orchestrator folder moves with it, and agents know a folder by its path, so its identity is carried to the new path: Claude Code's transcript folders for it, under `projects` in each account's configuration folder, so its past sessions are listed and resume; its entry in each account's `.claude.json`, trust with it; and its trust in each account's Codex `config.toml`. The tool server, which was called `agent-workbench`, is `chord`, so its tools are `mcp__chord__…`. The entries Chord wrote under the old name, in each `.claude.json`, each Codex config, and each project's hooks and Codex config, are renamed and point at the renamed daemon, with nothing doubled. An entry that ran the daemon from a folder of the user's own, Homebrew's for instance, keeps that folder and runs the daemon's new name there. Permission rules saved for the old server, in Claude Code's settings files of each account and project, and Codex's approvals of its tools, name the new one and stay as they were, allow, ask or deny, and a rule with a path into the old folder names the new one. In a project, a file git tracks is left as it is and listed for the user to change, and the two files a project shares with its team, `.claude/settings.json` and `.mcp.json`, have the old server's name changed where it stands and nothing else, their commands included. The window's own stored state moves to its new keys, and once Chord is on the new folder, paths in it into the old folder say the new one, so open projects, names, themes and each session's notes are kept.

Every file changed is listed in `~/.chord/migration.md`, under the time it was changed, and every file that could not be changed under a heading of its own. The move is under way until each file outside a project that needed it has been changed: a move cut off, or one that could not change a file, is taken up again at the next start, and Chord says so in a dialog. A finished move run again changes nothing. A project's files are checked again when it is opened, which also brings over a project no agent's state named, and what that changes is added to the list.

A development build moves nothing unless `CHORD_MIGRATE` is set, and uses an install under the old name where it is, so running one leaves the developer's own install as it was.

## An install from before the identifier com.elvalabs.chord

The desktop app's identifier is `com.elvalabs.chord`. Up to 1.0.0-beta.26 it was `com.elva-labs.agent-workbench`, and the system takes the two for different apps. `~/.chord` belongs to neither, so settings, notes and sessions are read as before. The system's web view keeps the window's storage in a folder named by the identifier: the open projects, session names and look, and the embedded browser's cookies and sites. The first start under the new identifier copies that folder before the window opens, leaving out caches. It is under `~/Library/WebKit` on macOS, `~/.local/share` on Linux and `%LOCALAPPDATA%` on Windows. The earlier folder stays as it was, so an older build opens with what it had. What is done in the older build after that stays there. Deleting the app's data when uninstalling on Windows, or with Homebrew's `--zap`, deletes both.

The earlier app's web view can hold or write its files for a moment after the app has closed. A copy that could not read a file, or whose files were written while it was made, is not used, and is made again for up to five seconds, and at least once however long the first one took. When the copy still cannot be made, or there is no room for it on the disk, Chord says so before its window opens, and you can quit to try again or open it without what the window kept. While the Chord from before the update is still open, the new one says so and quits, since both would use the same sessions and settings. The check is one way: an older build opened while the new one runs does not notice it, so quit Chord before you go back to one.

On macOS the keychain remembers which app may read each item, so a machine signed in to a Chord account is asked whether Chord may use what is stored in `com.elva-labs.chord.account`. It asks twice, once for the list of accounts and once for the account, which holds the sign-in and the account's keys. Always Allow answers it for good and leaves an older build its own access; Allow lets the one read through, so the question comes back. Deny changes nothing in the keychain, and Chord remembers it until it quits: it shows no account, syncs nothing and does not ask again by itself. It asks again when it is next opened, or when you do something that needs the keychain: press Sign in, which goes on with the sign-in the machine already has once allowed, sign out or delete the account, show, copy, save, enter or make an account key, add, approve or remove a machine or a phone, or export your data. macOS also asks again for what it had let Chord do, such as showing notifications and reading the Documents folder or a removable disk. Windows and Linux ask for nothing.

A development build copies nothing unless `CHORD_MIGRATE` is set. A folder one has made under the new identifier is kept beside the copied one, with `.set-aside` after its name.
