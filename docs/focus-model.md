# Focus model

## The rule

**The agent pane owns the keyboard.** Every keystroke goes to the agent
unless the app has explicitly reserved it, and the app reserves as little as
it can. The middle pane is a real TUI, not a text field. Claude Code binds
<kbd>Ctrl+C</kbd>, <kbd>Ctrl+R</kbd>, <kbd>Esc</kbd> and
<kbd>Shift+Tab</kbd>, and a shortcut that silently eats one of them turns
into a bug report about the agent.

This holds for a terminal session. An in-Chord session has no terminal:
the pane is the app's own conversation, and what it takes from the keyboard
is under [a session in Chord](#a-session-in-chord).

## What the app claims

Only <kbd>Cmd</kbd> shortcuts (<kbd>Ctrl</kbd> on Windows and Linux), and
the first step of a [shortcut of two steps](#shortcuts-of-two-steps), which
may hold <kbd>Ctrl</kbd> on macOS too. The default preset:

| Keys                                                                    | Does                                                        |
| ----------------------------------------------------------------------- | ----------------------------------------------------------- |
| <kbd>Cmd</kbd><kbd>1</kbd> / <kbd>2</kbd> / <kbd>3</kbd> / <kbd>4</kbd> | Focus sessions / agent / changes / terminal; while reviewing, <kbd>Cmd</kbd><kbd>1</kbd> peeks the sessions pane over the agent and puts it back; in [compact mode](reference/layout.md#compact-mode) it slides the pane in and back; while editing, see [the editor](#the-editor) |
| <kbd>Cmd</kbd><kbd>5</kbd>                                              | The keyboard to the [status bar](#the-status-bar)           |
| <kbd>Cmd</kbd><kbd>B</kbd>                                              | Show or hide the sessions pane; in compact mode, slide it in or back |
| <kbd>Cmd</kbd><kbd>\\</kbd>                                             | Show or hide the right pane: the changes, or the agent while editing |
| <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>E</kbd>                              | Agent or editor in the middle                               |
| <kbd>Cmd</kbd><kbd>J</kbd>                                              | Show or hide the terminal panel                             |
| <kbd>Cmd</kbd><kbd>T</kbd>                                              | A new shell in the terminal panel, opening it, with the keyboard in it |
| <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>↓</kbd> / <kbd>↑</kbd>               | Next or previous session, or shell when the panel has focus |
| <kbd>Cmd</kbd><kbd>.</kbd>                                              | Go to the next session that needs you                       |
| <kbd>Ctrl</kbd><kbd>X</kbd> then <kbd>S</kbd>                           | Send every message waiting in an in-Chord session now, in the order they were written; nothing while none waits |
| <kbd>Cmd</kbd><kbd>D</kbd>                                              | Open or close the file viewer, in agent mode                |
| <kbd>Cmd</kbd><kbd>E</kbd>                                              | Diff, whole file or rendered; in the editor, Edit, Diff or Preview |
| <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>A</kbd>                              | Changed files or all files                                  |
| <kbd>Cmd</kbd><kbd>F</kbd>                                              | Filter files, when a list pane has focus; find in the file, when the editor has it; find in the conversation, in an in-Chord session's pane |
| <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>F</kbd>                              | Search in files                                             |
| <kbd>Cmd</kbd><kbd>N</kbd>                                              | In agent mode, a new session in the project on screen; in the editor, a new untitled file |
| <kbd>Alt</kbd><kbd>Cmd</kbd><kbd>N</kbd>                                | A new file in the tree, in editor mode                      |
| <kbd>Cmd</kbd><kbd>S</kbd>                                              | Save the file in front, in editor mode                      |
| <kbd>Cmd</kbd><kbd>W</kbd>                                              | Close what is in front: see [closing](#closing-what-is-in-front) |
| <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>T</kbd>                              | Cycle theme: light, dark, system                            |
| <kbd>Cmd</kbd><kbd>=</kbd> / <kbd>-</kbd> / <kbd>0</kbd>                | Larger or smaller text, or its usual size: in the terminal or the editor that has focus, and otherwise in the session on screen, a terminal alone or all conversations at once. See [zoom](reference/layout.md#zoom) |
| <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>C</kbd>                              | Show or hide quick chats; <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>M</kbd> off macOS, where <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>C</kbd> copies in a terminal |
| <kbd>Cmd</kbd><kbd>P</kbd>                                              | Go to a session, chat or project                            |
| <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>P</kbd>                              | Open the command palette                                    |
| <kbd>Cmd</kbd><kbd>,</kbd>                                              | Open the settings                                           |

Two shortcuts differ on Windows and Linux, where <kbd>Ctrl</kbd><kbd>T</kbd> is
the process's in a terminal: a new shell is
<kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>T</kbd> there, as in a terminal
emulator, and cycling the theme is
<kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>D</kbd>. A stored table with no shortcut
for a new shell and the theme on <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>T</kbd>
is read with the theme on <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>D</kbd> and the
new shell on <kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>T</kbd>.

A new session and a new untitled file are the only two actions that may have
one shortcut. The mode of the window decides which of them it is. Give either
another shortcut in the settings and both work in both modes. A stored table
with no shortcut for a new session keeps every shortcut it has: a new session
is given <kbd>Cmd</kbd><kbd>N</kbd>, or, where another action has that,
<kbd>Cmd</kbd><kbd>N</kbd> with <kbd>Shift</kbd> or <kbd>Alt</kbd> added.

Unbound <kbd>Cmd</kbd> shortcuts pass through rather than being swallowed.

## The shortcuts are the user's

Settings, from the native menu or <kbd>Cmd</kbd><kbd>,</kbd>, holds the whole
table: pick a preset, or click a shortcut and press a new one. The keys are one
tab of it; the appearance and the look, the fonts and the colours, live
updates and plugins are the others, in [settings](settings.md). The one rule
that does not move is the modifier: every shortcut carries <kbd>Cmd</kbd>
(<kbd>Ctrl</kbd> elsewhere), because the keys without it belong to whatever
terminal has focus, and <kbd>Ctrl+C</kbd> and <kbd>Ctrl+R</kbd> are refused
outright since on Windows and Linux they are the agent's. A shortcut another
action holds is refused with the name of that action. The first step of a
shortcut of two steps may hold <kbd>Ctrl</kbd> in place of <kbd>Cmd</kbd> on
macOS, because it never begins in a terminal, as the next section says.

The **Vim** preset lays movement between panes on <kbd>h</kbd>, <kbd>j</kbd>,
<kbd>k</kbd> and <kbd>l</kbd>, as the panes lie: sessions to the left,
changes to the right, the terminal below, the agent above it. The terminal
panel toggles on <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>J</kbd>, and sessions
step on <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>N</kbd> and <kbd>P</kbd>. The command
palette opens on <kbd>Cmd</kbd><kbd>;</kbd> there, since
<kbd>Shift</kbd><kbd>Cmd</kbd><kbd>P</kbd> steps sessions. Going to a session
or project stays on <kbd>Cmd</kbd><kbd>P</kbd>, and the editor's shortcuts,
close, a new shell's and the status bar's are the default's.

A shortcut with <kbd>Alt</kbd> is read from the key's place on the keyboard,
since on macOS <kbd>Option</kbd> turns a letter into another character.

## Shortcuts of two steps

A shortcut may have a second step: a key pressed after the first, with or
without the modifier, such as <kbd>Ctrl</kbd><kbd>X</kbd> then <kbd>S</kbd>.
The first step waits a second and a half for the second, and the status bar
says so meanwhile, as in "Ctrl+X, then…" (⌃X on macOS). A second step that
completes a shortcut does its action and types nothing. Any other key ends
the wait and goes where it would have gone, and so does the wait running
out. <kbd>Esc</kbd> ends it and goes no further, except in a terminal,
where it ends it and goes on to the terminal. <kbd>Shift</kbd>,
<kbd>Ctrl</kbd>, <kbd>Alt</kbd> or <kbd>Cmd</kbd> pressed alone keep it
waiting, so <kbd>Ctrl</kbd><kbd>X</kbd> then <kbd>Shift</kbd><kbd>S</kbd> is
a step of its own. The first step's modifier may be held on through the
second key: <kbd>Ctrl</kbd><kbd>X</kbd> then <kbd>Ctrl</kbd><kbd>S</kbd> sends
as <kbd>Ctrl</kbd><kbd>X</kbd> then <kbd>S</kbd> does, unless another
shortcut is <kbd>Ctrl</kbd><kbd>X</kbd> then <kbd>Ctrl</kbd><kbd>S</kbd>
itself.

Send waiting messages now that cannot send says why in the status bar, such
as that no message waits or that a request waits on an answer first.

A first step that means something where it is pressed keeps that meaning
and begins nothing:

- **In a terminal**, the agent's or a shell in the panel, a first step with
  <kbd>Ctrl</kbd> is the process's, which is every first step on Windows
  and Linux. A first step with <kbd>Cmd</kbd> on macOS begins anywhere. An
  in-Chord session's pane is no terminal, and its composer is a text field.
- **In a text field or the editor**, select all, paste, undo and redo, and
  keys that are not characters stay the field's. Cut and copy stay the
  field's while something is selected, and always in the editor, so
  <kbd>Ctrl</kbd><kbd>X</kbd> on Windows and Linux cuts a selection and
  begins a shortcut with none. On macOS the field keeps <kbd>Ctrl</kbd> with
  the keys the system's text fields answer, such as <kbd>Ctrl</kbd><kbd>A</kbd>
  and <kbd>Ctrl</kbd><kbd>K</kbd>, and <kbd>Ctrl</kbd><kbd>X</kbd> is not
  among them.
- **In a page of the browser or the native menu** no shortcut of two steps
  begins. A dialog, or a palette opening, ends one waiting.

A shortcut of one step that is the first step of another is refused, as two
equal shortcuts of two steps are, with the name of the action that holds
it. How the settings record one is in
[keys](reference/settings.md#keys).

## The palettes

Two lists share one field over the window. What is typed narrows the
list to the entries holding every word of it, in any order, as
[the tree's filter](reference/layout.md#the-field-above-the-tree) does.
<kbd>Up</kbd> and <kbd>Down</kbd> move the cursor and <kbd>Enter</kbd>
picks. The cursor starts on the first entry that can be picked, and stays on
the same entry while sessions change state and move under it.

**Go to** opens on <kbd>Cmd</kbd><kbd>P</kbd> and lists the sessions, then the
projects. A session matches on its name or on the label of its project.
With several computers, both palettes find sessions across them as you
type. A tag names the computer for a session elsewhere.
Each session has a dot for its state, its project and the time since it was
last active. With nothing typed, the sessions stand under Last seen in the
order they were last on screen, the latest first and without the one on
screen, so <kbd>Enter</kbd> goes back to the previous one, whatever the agents
have done since. The order is kept over a restart. The sessions that have not
been on screen follow under Not opened yet, one that asks first and then by
their latest change. What counts as on screen:

- A chat opened in the main window counts as a session does, and stands among
  them. The other chats have a heading of their own.
- A session only passed with <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>↓</kbd> or
  <kbd>↑</kbd> does not count. The one the stepping stops at does, after a
  second on screen or as soon as another is opened.
- A session put away in Earlier or stopped is passed over until it is opened
  again. Typing finds it. One put away while it is on screen counts again once
  you write in it or answer what it asks there. One the sessions list shows
  [out of Earlier](reference/sessions.md#what-a-row-says) without it being
  opened stands under Not opened yet: it is active again, asks or is unread,
  or one it started runs, asks or is unread.

Once something is typed, the sessions that match stand under one heading in
the same order, with the one on screen last. Every open project is listed, with how many of the
sessions the sessions pane draws under it are live, or the time since it was
last used, the most recently used
first. Once something is typed, the past sessions of the open projects that
match on their name or their project follow the open sessions, the latest
first, up to fifty. They are the ones the sessions pane shows under a
project's Earlier fold and behind its older ones, and none is listed while
nothing is typed. <kbd>Enter</kbd> on one resumes it where it ran, as picking
it in the pane does. <kbd>Enter</kbd> on a session shows it and puts the keyboard in its
agent, as a click on its row does. On a project it brings the project forward
and counts it as used, as [sessions](reference/sessions.md#active-and-inactive) orders
them, opening no session, as a click on its header does, with the keyboard in
the sessions pane, on the project. The project of the session on screen
leaves that session there, with the keyboard in its agent. A sessions pane that is folded opens for
that, or peeks over the panes beside it while reviewing, so the viewer stays,
and in compact mode. In a window too narrow for the pane it stays folded, and
the keyboard goes to the agent pane, on its New session button when no session
is on screen. <kbd>Cmd</kbd><kbd>Enter</kbd> on either asks for a new
session in that project, on its line of defaults, as below. A <kbd>&gt;</kbd> typed as the first character
switches to the commands, with the rest of what was typed. Go to lists no
commands, except that once something is typed the command for the file in the
viewer is listed when it matches, after the sessions and projects, or before
them when what was typed is the start of its name, so Enter on "preview" runs
Preview file.
With nothing open
the list holds one row, Open project. The footer names only what the list on
screen can do.

**Commands** open on <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>P</kbd> and list every
action the keys can do, each with its shortcut, and the ones that have none: new
session, new session in the project on screen, Open project, New project,
and Preview file or Show source for the file in the viewer when it
is Markdown, HTML, Mermaid or SVG (the commands have no shortcut). With a
text file shown as text in the editor, Turn word wrap on or Turn word wrap off
is listed too, with its shortcut, in place of the action of that name. With
a project's files listed, Collapse all folders closes every folder of the
file tree. Picking an action does what its shortcut does. The first entry
goes to the next session that needs you, as <kbd>Cmd</kbd><kbd>.</kbd> does (see
[sessions](reference/sessions.md#active-and-inactive)). It shows how many are waiting, and with none it
cannot be picked.
For the session on screen, [Move this session to…](reference/sessions.md#moving-a-session-to-another-machine)
asks which machine. A session on another machine offers
[Move here](reference/sessions.md#moving-a-session-here) when available.

After the app's come the commands that the
[plugins](plugins.md#palette-commands) running where the project on screen is
put there for it,
each with the plugin's name beside it and found by that name as well as its
label. None are listed while no project is on screen, and none can take a
label the app's own commands use. Picking one puts the palette away and tells
the plugin, which opens its page, an address or a new session's card; when
the plugin is not running or does not answer, the status bar says so.

From the second letter typed, the commands also find [settings by
name](reference/settings.md#finding-a-setting), up to eight, under the heading
Settings after the commands. When what is typed is part of a setting's name
as it stands and of no command's, as "text size" is, the settings come first
and the commands follow under a heading of their own. <kbd>Enter</kbd> opens the
settings at the row and changes nothing.

**A new session** is asked for in the same field. It is the one way a session
is started: <kbd>Cmd</kbd><kbd>N</kbd> in agent mode, the + in the sessions
pane, a project's New session, the agent pane's button and the commands all
open it here. <kbd>Cmd</kbd><kbd>N</kbd> and the + take the project on
screen, and <kbd>Backspace</kbd> takes it out to pick another. With no
project on screen, or the orchestrator's folder or a chat there, the project
is asked first, unless only one is open: the one on screen above the others, then by
when they were last used. With the project known, one line reads `New
session` with what it starts on and how it runs, such as `Claude Code · in
Chord`, or with accounts `Work account · Claude Code · in a terminal · Work
login`, and <kbd>Enter</kbd> starts it: the project's account and its
workflow, else the harness last started in it, the way last picked for it
there or else the way its [setting](reference/settings.md#sessions) says. Under it, where there is anything to choose,
Change asks the rest a step at a time. Typing on the line lists everything
Change would ask, narrowed by what is typed: the harnesses, each in the ways
it runs, with the workflows while agents and teams are off, then the
accounts, each under its heading. With a harness's name typed the cursor is
on the way it would start, and with a way typed, such as `term`, on the
harness in use; it leaves that harness only for one whose name begins with
what is typed. <kbd>Enter</kbd> on one starts the
session with that one answer changed, so `cod` and <kbd>Enter</kbd> start
Codex under the account the line named. With nothing to choose, the line
takes no text.

While [agents](reference/settings.md#agents) are on, a session in Chord also
works as an agent, or leads a team. Under Change a row, As, names the agent:
`No agent`, or the one last picked in the project, marked `last picked`,
which the line names too, as in `Claude Code · in Chord · Reviewer`.
<kbd>Enter</kbd> on As asks which, under `As which agent`: No agent
and each agent under Agents, with a lock on each that reads only, then each
team under Teams with its members. The cursor starts on the agent the row
named, and <kbd>Enter</kbd> starts the session as the one picked, on the
harness and the account the line named; <kbd>Backspace</kbd> on an empty
field goes back to the line. Typing on the line lists the agents too, under
`As which agent`, and the teams under `Leading which team`: a team by its name, and every team by the word `team`. Beside the list, the team under the cursor says whom you talk to, over its steps. Agents and teams
do not run in a terminal. Where the line starts a terminal, As still offers
them, and each says that it starts in Chord, this time only; the project's
next session starts in a terminal again, as no agent. A session that follows
a workflow, or whose harness runs only in a terminal, works as none: the row
is dimmed, says why, and the cursor passes over it, and typing finds no agent
or team.
In a project that follows a workflow the line starts the workflow, so As is
dimmed there with `under a workflow`; a harness picked through Change or
typed on the line leaves the workflow, and that session is asked its agent
as any other in Chord. While a session that another started in a
different project is on screen, the project on screen is the starter's, as
[sessions](reference/sessions.md) describes, both here and for the command that starts
a session in the project on screen. Change asks the account, when accounts are named in the
[settings](reference/settings.md#accounts), with the project's own under the cursor;
then how it runs, when there is a workflow, more than one harness or more than
one way to pick between: with agents and teams off, the workflows under one heading, offered once a workflow has been
turned on for new sessions or for a project, the project's own first and
marked as the project's workflow or the default, each with the models it
runs on, and under another the harnesses to run alone, with no workflow. With
them on, only the harnesses to run alone, so in a project that follows a
workflow, going through Change leaves the workflow, while an account typed
on the line keeps it. The cursor starts on the project's workflow where one
is offered, else on the harness last started in the project.

A harness that runs both ways has two rows there, in a terminal and then in
Chord, always in that order, each with what it gives. The cursor starts on
the way in use, so <kbd>Enter</kbd> straight away keeps it, whether the list
is opened by key or by mouse, after the account or by stepping back to it.
Its row says why it is the one, `your setting` or `last picked`, and goes on
saying so once the cursor moves. A pointer at rest where the list comes up
moves no cursor, and the second click of a double click picks nothing. Until
the cursor is moved it follows the way in use, as when the setting is switched
while the list is open. Typing narrows the rows as it does on the line. A way
picked is kept for that harness in the project, until the harness's setting is
switched. Change does not ask the agent: a session it starts in Chord works as
the agent the line named.

A step with nothing to choose is not asked. Each
answer stays in the field as a chip, and <kbd>Backspace</kbd> on an empty
field takes the last one back, one step to a press however long the key is
held; with none taken it goes back to the line of defaults, and from that
line to the project, or to the list the session was asked for from, go to
or the commands, with what was typed there still in the field. The last answer, or Enter on the line, brings the project forward and starts the
session, and the keyboard goes to the new agent. Backing out starts nothing and
changes nothing.

In every list <kbd>Home</kbd> and <kbd>End</kbd> move the cursor to the first
and the last row while the field is empty, so <kbd>Home</kbd> reaches No
agent; with text in the field they move the caret in it.

<kbd>Escape</kbd> puts the palette away from any step, and so does the shortcut
of the list that is up: <kbd>Cmd</kbd><kbd>P</kbd> for go to,
<kbd>Shift</kbd><kbd>Cmd</kbd><kbd>P</kbd> for the commands and a new session,
and <kbd>Cmd</kbd><kbd>N</kbd> in agent mode for a new session. The other
shortcuts switch to their lists. Holding one down opens its list once. The keyboard goes back where it was.
While the palette is up it has the keyboard and no other shortcut reaches past
it, except that Settings opened from the app's menu puts the palette away
first.

While a dialog, the settings among them, or an agent's question over the
window is up, no shortcut acts on what is behind it, so the keyboard stays
where the dialog has it. Only the shortcuts that close what is in front, open
the settings and change the theme still do something, and the settings open
only over an agent's question, not under another dialog. The path asked for
before a new file is saved keeps the shortcuts in the same way while it has the
keyboard. A new session, a new shell, a new untitled file and the shortcut to the status bar
do nothing either while a question in a strip holds the keyboard.
Answering the question gives the keyboard back to
the pane that has the focus.

A plan or a review's record opened from a team's run belongs to its
conversation. When another session comes to the front it goes out of sight with
the conversation and holds nothing, and it is there again, with the keyboard,
when that conversation comes back.

## Closing what is in front

<kbd>Cmd</kbd><kbd>W</kbd> closes what is in front, wherever the keyboard is,
and never more than that. It closes the first of these that holds:

- the palette;
- the dialog in front, as Escape or its Cancel does, the one on top first where
  one stands over another. An agent's question over the window is answered no,
  once it takes an answer. A dialog that cannot be left yet, such as the
  account key that waits to be saved, stays, and nothing behind it closes;
- nothing, while a question in a strip holds the keyboard: a second press
  neither answers it nor reaches past it;
- the shell in front, while the terminal panel has the keyboard;
- the browser's tab in front, while the browser is shown, in the viewer or
  in the editor's place;
- in editor mode, what the agent presented or a plugin's page in the
  editor's place, else the editor's tab in front, from the agent's terminal
  or conversation as much as from the tree;
- while reviewing, the viewer;
- otherwise the window.

It never closes a session: a session is closed from its row, which says
what goes with it. Close in the File menu does the same as the shortcut, and
is named for what it would close: Close Tab, Close Shell, Close Viewer or
Close Window.

A shell at an idle prompt closes at once. One with something still running
in it, a dev server say, comes to the front and asks first, by the shortcut,
its row's <kbd>Delete</kbd> or its ×: the question names what runs and
holds the keyboard on Cancel, <kbd>Escape</kbd> cancels, and either answer
gives the keyboard back where it was, the shell or its row. The question
goes, closing nothing, when the panel is hidden or the session or project
on screen changes, and the shortcut pressed again while the keyboard is
elsewhere puts it back on Cancel. What a shell's prompt keeps running for
itself, such as a git status daemon, does not count, and a shell started
inside the shell counts for what it runs.

Closing a session from its row closes the shells that belong to it, and
closing a project every shell that started in it, so either asks first
while one of those has something running. The question goes up at the top
of the sessions pane, in the words of the window's below: how many busy
shells, what runs in each, and that closing stops them, with Cancel
holding the keyboard. Asked together with unsaved edits, the edits'
question adds a line about the busy shells. Idle shells go without a
question.

Closing the window ends the app, and every session and shell running in it.
So the window's close, by the shortcut, by Close Window on
<kbd>Shift</kbd><kbd>Cmd</kbd><kbd>W</kbd>, by the red button or by the
controls the app draws, and the app's quit, ask first while a session is
working on a turn, a shell has something running in it, by the rule above,
or the editor holds unsaved edits. The question names only what can be
lost. It is a sheet in the middle of the whole window, holding the
keyboard as a question in a strip does. It says how many sessions are
working, as the sessions pane's dots say, and, of those, how many wait on
you for a permission, what runs in each busy shell and, for one not on
screen, the session or project it belongs to, and names every unsaved
file. Its answers are a row walked by the arrow keys, the
way out to give first and Cancel last, and Cancel holds the keyboard, so
<kbd>Return</kbd> keeps everything. A session open at rest loses nothing, since it
comes back as a row to resume, so it is not counted or mentioned, nor is
one stopped with something unread, a row left from the last quit or an
idle shell. A window with no session working, no busy shell and nothing
unsaved closes without a question. There is no setting to turn
the question off. How it is held for unsaved edits is in
[the editor](editor.md#nothing-unsaved-goes-unasked).

Sessions and shells on another machine do not stop with the app: the
machine keeps them. They ask by the same rule, and the question says they
keep running there and that Chord picks them up when it opens again,
beside what here stops with the app. Its answers are Quit, Stop them and
quit, which ends them on that machine first, or Stop all and quit when
some run here too, and Cancel. A machine out of reach is offered no stop,
and the question says so. See [remote](remote.md#when-the-connection-goes-away).

On Windows and Linux the shortcut is <kbd>Ctrl</kbd><kbd>W</kbd> outside a
terminal, which keeps it, since it deletes a word there;
<kbd>Ctrl</kbd><kbd>Shift</kbd><kbd>W</kbd> closes from anywhere, a terminal
included, as in a terminal emulator. A close shortcut moved in the settings
takes its Shift form with it, unless another action holds that. On macOS
a terminal keeps <kbd>Ctrl</kbd><kbd>W</kbd> and
<kbd>Cmd</kbd><kbd>W</kbd> is the app's from everywhere.

## What the app never claims

- **<kbd>Tab</kbd> does not move focus between panes.** It is completion
  inside the TUI, and <kbd>Shift</kbd><kbd>Tab</kbd> is Claude Code's mode
  switch. Pane focus moves on <kbd>Cmd</kbd><kbd>1/2/3/4</kbd> or a click.
  Outside a terminal Tab walks the controls, as
  [Tab and the controls](#tab-and-the-controls) says.
- **<kbd>Ctrl</kbd> shortcuts belong to the agent** on macOS, where the app
  modifier is <kbd>Cmd</kbd>. On Windows and Linux the modifier is
  <kbd>Ctrl</kbd>, so the bound shortcuts are taken from the terminal there,
  and <kbd>Ctrl+C</kbd> and <kbd>Ctrl+R</kbd> are never among them, nor
  <kbd>Ctrl+W</kbd>, which closes only outside a terminal. A first step of two
  is never taken from a terminal, as
  [shortcuts of two steps](#shortcuts-of-two-steps) says.
- **<kbd>Esc</kbd> belongs to whichever terminal has focus.** The agent needs
  it, and so does a shell in the panel, and the editor keeps its own. An
  in-Chord session's composer takes it to stop a running turn. A pane that
  owns focus may use it: the file viewer closes on it and leaves the keyboard
  in the tree, or gives it back to the name in an answer the file was opened
  from, and a list pane hands the keyboard back to the agent, or in
  editor mode to the editor. This is the one key whose meaning
  depends on context, so the resolution takes the focus state and lives in one
  testable place. The one exception is a popover the user opened from a
  header, such as a workflow tag's rules or where a run stands: while it
  is open, Esc puts it away wherever the keyboard is and reaches nothing
  else, since a click does not move the keyboard on every platform and the
  key that closes a popover must never also stop the agent's turn. With no popover open, Esc is the
  terminal's or the composer's again. Find in an in-Chord session's
  conversation is put away the same way from its thread and its composer,
  before the composer would stop a turn with it.
- **A pane that goes away does not keep the keyboard.** When the window
  narrows past the sessions or changes pane while it has focus, the keyboard
  goes to the agent pane; when editing hides the agent, it goes to the files
  pane. A dialog or the palette that holds the keyboard
  at that moment keeps it, and hands it to the agent pane when it goes.
- **<kbd>Shift</kbd><kbd>Enter</kbd> is a new line in the agent pane.** The
  terminal would send the same carriage return as for <kbd>Enter</kbd>, so
  the app sends Meta+Enter, which Claude Code takes as a newline. A shell in
  the panel gets the plain return, and an in-Chord session's composer
  breaks the line.
- **A click in a terminal is the program's.** Links open on
  <kbd>Cmd</kbd>+click (<kbd>Ctrl</kbd> elsewhere), bare URLs and links the
  program marked up alike. A plain click is left to the TUI.

## Tab and the controls

Outside a terminal and the editor, <kbd>Tab</kbd> and
<kbd>Shift</kbd><kbd>Tab</kbd> walk the window's controls in reading order,
as on any page, and they do so in WebKit, the app's own webview on macOS,
as everywhere else. WebKit passes over a button, a link or a popup on Tab
unless the system's full keyboard access is on, so the app makes every
control a stop as it is drawn, by one rule for the whole window:

- **A single control is a stop of its own**: a header's buttons, a dialog's
  buttons, the fields, the folded sessions column.
- **A list is one stop**: the sessions pane, the tree, a segmented choice,
  a row of tabs, the settings' sections, the shells in the terminal panel,
  the folders on another machine. Tab lands on the item chosen, or the
  first. The arrow keys walk the list, <kbd>Home</kbd> and <kbd>End</kbd>
  jump, and <kbd>Enter</kbd> or <kbd>Space</kbd> does what a click on the
  item does; moving picks nothing, except that the settings' sections show
  as the arrows reach them. <kbd>Delete</kbd> closes the tab under the
  keyboard, as its × does, and the keyboard stays on the row.
- **A shell's row** in the terminal panel goes to its shell: a click,
  <kbd>Enter</kbd> or <kbd>Space</kbd> on it shows the shell and puts the
  keyboard in it. <kbd>Delete</kbd> closes the shell under the keyboard,
  as its × does, asking first when something runs in it, and the keyboard
  stays on the rows.
- **A menu** opens with the keyboard on the choice in force, or its first
  item. The arrows walk it, <kbd>Enter</kbd> picks, <kbd>Esc</kbd> closes it
  back to its button, and <kbd>Tab</kbd> closes it on the way on. A list
  walked from a field, the palette's or the sessions to resume, is walked
  from the field and is no stop of its own.
- **A terminal keeps Tab**, and so does the editor, where it indents. The
  terminal panel's list and its tools come before its shells, so they are
  reached first, and the status bar comes before the panel for the same
  reason.
- **A dialog, the palette and a question in a strip keep Tab inside**: past
  the last stop it comes round to the first. A question in a strip is one
  put in a pane before something is taken away, such as closing a tab with
  unsaved edits; it takes the keyboard when it opens, on Cancel, which is
  drawn ringed however the question came up. The questions an
  agent puts, whether it may start a session or change a setting, over
  the window or in the asking session's dock, take neither the
  keyboard nor Tab: the keyboard stays with the
  agent, and their buttons are stops in reading order. A pane that is
  narrowed away, hidden, or under a dialog takes no Tab, and a peeked
  sessions pane goes back when Tab leaves it rather than let Tab reach the
  pane under it.
- **Wherever Tab lands is drawn** in the look's own way: a ring in the
  accent, a list's cursor on its row, a field's caret, and on a divider a
  line in the accent with its grip at the middle while the status bar names
  the keys it takes, as [dividers](reference/layout.md#dividers) says.

A control added anywhere in the window, the status bar included, follows
the rule without any work of its own. A list that walks its own items, as
the sessions pane and the conversation's dock do, keeps the stops it gives
them.

## A session in Chord

The agent pane of an in-Chord session is a composer, a thread and, while
the agent waits on the user, a dock between them; see
[sessions](reference/sessions.md#sessions-in-chord). Focusing the pane by key, or
the session coming on screen in it, puts the keyboard in its composer,
unless another control of that same session has it, or a control of the
pane's own, such as the workflow tag or a run's chip in its header, as
for a terminal; a
session going off screen lets the keyboard go. With no composer, the
keyboard goes to Resume once the session has ended, and to the card that
asks before a session can run, which is read before its buttons are
reached.

| Keys | Does |
| --- | --- |
| <kbd>Enter</kbd> | Sends the message; while the agent works it waits for the turn |
| <kbd>Shift</kbd><kbd>Enter</kbd> | Breaks the line |
| <kbd>Cmd</kbd><kbd>Enter</kbd> | Sends the messages that wait for the turn now, while they can go now, and with words written while the agent works, sends those and has them go now too; Ctrl off macOS. Named in the hint only while no action of the keymap holds it |
| <kbd>Cmd</kbd><kbd>Shift</kbd><kbd>Enter</kbd> | Takes the newest of the user's own waiting messages back into the composer; Ctrl off macOS |
| <kbd>Esc</kbd> | Stops the running turn; with none running, closes the viewer while reviewing, hands the keyboard back to the editor in editor mode, and does nothing else. While a header's popover or find is open it puts that away instead, and stops nothing |
| <kbd>Esc</kbd> <kbd>Esc</kbd> in an empty composer | With the agent at rest, in the working mode, two within about 0.6 seconds open the list of the user's own messages over the composer, to go back to before one; the first says what a second does. A burst in which an <kbd>Esc</kbd> did anything else, such as stopping a turn or closing a menu, opens nothing, so tapping <kbd>Esc</kbd> during a turn only stops it. Key repeats count for nothing |
| <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>Home</kbd> <kbd>End</kbd> in that list | Mark a message; the thread brings it into view under a line and fades what would leave with it |
| <kbd>Enter</kbd> in that list | Turns it into the choices for the marked message: the conversation, the conversation and the files, only the files, each where the agent can |
| <kbd>1</kbd> <kbd>2</kbd> <kbd>3</kbd> or <kbd>Enter</kbd> in the choices | <kbd>Enter</kbd> takes the marked one: the session goes back, and the message's words come back to the composer. A digit takes a choice that can be undone, and only marks one that cannot, for <kbd>Enter</kbd> to take. A choice marked by a key names all its files; one whose files wait behind a count names them first, and is taken on the next press |
| <kbd>Esc</kbd> in the choices / in the list | Back to the list / closes it; typing closes it and types |
| <kbd>↑</kbd> in an empty composer | Goes to the dock, when something waits there: the agent's own requests or those of the sessions it started; <kbd>Esc</kbd> there comes back. With nothing there, takes the newest of the user's own waiting messages back into the composer, the caret at its start |
| <kbd>↑</kbd> again, the caret at the start | While the composer holds only what <kbd>↑</kbd> took back, unchanged, takes the one before, ahead of it; each comes back in the order sent, and <kbd>Enter</kbd> sends them as one. Once the words or the caret move, <kbd>↑</kbd> moves the caret |
| <kbd>/</kbd> first in the composer | Opens the harness's commands and skills, for a harness that lists them |
| <kbd>↑</kbd> <kbd>↓</kbd> in the slash menu | Mark a command or skill |
| <kbd>Tab</kbd> or <kbd>Enter</kbd> in the slash menu | Puts the marked one in the composer, a space after it |
| <kbd>Esc</kbd> in the slash menu | Closes the menu, keeping what is written; it stops nothing |
| <kbd>@</kbd> at the start or after a space | Opens the project's files, where it has a git repository |
| <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>Tab</kbd> or <kbd>Enter</kbd>, <kbd>Esc</kbd> in the files menu | As in the slash menu: the file goes in as its path, a space after it |
| <kbd>Backspace</kbd> right after a mentioned file | Takes the whole mention out |
| <kbd>:</kbd> and two letters at the start or after whitespace | Opens the emojis whose name or keyword they begin, an exact name first, then the commonly used. Only as it is typed, not when pasted or passed with the caret, and never inside code between backticks, so `std::thread`, `12:30` and `key: value` are text |
| <kbd>↑</kbd> <kbd>↓</kbd>, <kbd>Tab</kbd> or <kbd>Enter</kbd>, <kbd>Esc</kbd> in the emoji menu | As in the slash menu: the emoji goes in where the name was, with nothing after it. With no emoji to list, <kbd>Enter</kbd> sends the message |
| <kbd>:</kbd> closing a name typed in full | Makes it the emoji; one undo brings the typed name back |
| <kbd>Ctrl</kbd><kbd>Cmd</kbd><kbd>Space</kbd> or <kbd>Fn</kbd><kbd>E</kbd> on macOS | The system's emoji palette, which puts what is chosen at the caret; the composer leaves both to the system |
| <kbd>Tab</kbd> | Moves between the thread, the dock's folds and choices, and the composer's controls, in reading order |
| <kbd>↑</kbd> <kbd>↓</kbd> in the thread | Moves through its folds, steps, links, the files its answers name, each once in an answer, and Copy buttons, and the Send now and Take back of the messages that wait; <kbd>Home</kbd> and <kbd>End</kbd> go to the first and the last of the whole conversation, the last being under what waits, the thread following its foot again after <kbd>End</kbd>, and <kbd>Esc</kbd> goes back to the composer, once find is closed |
| <kbd>Cmd</kbd><kbd>F</kbd> | Opens find over the thread with the keyboard in its field; with find open, selects the words in it |
| <kbd>Enter</kbd> / <kbd>Shift</kbd><kbd>Enter</kbd> in find | The next match, or the one before, coming round at the ends |
| <kbd>Cmd</kbd><kbd>G</kbd> / <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>G</kbd> | The same, from anywhere in the session's pane while find is open, unless an action holds the shortcut |
| <kbd>Esc</kbd> in find | Closes it and gives the keyboard back where it was; it stops nothing |
| <kbd>Esc</kbd> while find is open | In the thread, or in the composer with no menu open, closes find and stops nothing; the next <kbd>Esc</kbd> does what it does there |

Every control of the view is reached by keyboard alone, by the rule in
[Tab and the controls](#tab-and-the-controls). The lists in it are one stop
each: the thread, where the arrows move through its folds, steps, links
and Copy buttons from what is in view, drawing what is not drawn yet as
they come to it, each Copy after what it belongs to and shown while the
keyboard is on it, and <kbd>Enter</kbd> opens or presses one, and the
dock's choices. The composer's
controls, attach, the model and the mode, the workflow before the first
message, Send and Stop, the dock's folds,
and the buttons of the cards that ask before a session can run are stops
of their own in reading order. A model a workflow holds is a stop too,
which opens nothing and says the workflow sets it. The
model's, the mode's and the workflow's menus open with
<kbd>Enter</kbd> on the choice in use, are walked with the arrows,
<kbd>Home</kbd> and <kbd>End</kbd>, pick with <kbd>Enter</kbd>, and give the
keyboard back to the composer's field once a choice is picked, or to their
chip on <kbd>Esc</kbd>. Focus is always drawn where the keyboard
is.

The dock's choices are one stop for the keyboard. The arrow keys move
between them, <kbd>Home</kbd> and <kbd>End</kbd> jump, <kbd>Enter</kbd> or a
digit picks one, and the first is the choice that allows the call once and
remembers nothing. The digits are the same in every request: <kbd>1</kbd>
allow once, <kbd>2</kbd> for this session, <kbd>3</kbd> don't allow,
<kbd>4</kbd> always and <kbd>5</kbd> don't allow, and stop. One that is not
offered answers nothing and says which digit refuses, and <kbd>4</kbd> and
<kbd>5</kbd>, where they stand behind More, take a second press. The keyboard
is on an answer only where the arrows or <kbd>Tab</kbd> took it, the
<kbd>↑</kbd> that reaches the dock from the composer among them. In every
other case it is on the card itself: after a click on the card or on an
answer, a question's too, after the first press of <kbd>4</kbd> or
<kbd>5</kbd>, after <kbd>Esc</kbd> from the words of a denial, and when a
request takes the place of another. The digits count from there, while
<kbd>Enter</kbd> and <kbd>Space</kbd> answer nothing. One arrow goes from the
card to its first answer, and what the pointer passed over never decides
which one that is. The dock never takes the keyboard by itself, so nothing
typed for something else answers it, and its digits answer only while it has
the keyboard: the composer says Up reaches it, and a lone digit sent from the
composer while it waits goes as a message only on a second Enter. With a
question of the agent's own docked, that message is the user's reply to
it: the question is settled without an answer and the agent reads the
digit as the message it is, and the line under the composer says the
question will close. A question's options move the same
way; where one pick answers the question, picking it answers. A denial that
asks for words takes them in a field where <kbd>Enter</kbd> denies and
<kbd>Esc</kbd> goes back to the card. Once an answer is on its way, a refusal
with or without words among them, the keyboard goes to the card, and from
there to the card of the next request or back to the composer, and so it does
when the request with the keyboard goes by itself: a question that settles
itself, or a permission the agent withdraws. A request of a session this one
started is answered with the same keys, its Open a stop of its own before
the choices; a terminal session's ask has one choice, Open, which
<kbd>Enter</kbd> takes to that session with its terminal focused. While the
keyboard is in the dock the request it is on stays there whatever arrives,
and a request takes no key or click for half a second after it comes on
screen, by itself or with its session, so a key pressed as it appears never
answers it. Once an answer is sent its choices stay
in place, faded, until the agent takes it, and the keyboard stays in the
dock until then and passes on to the next request or the composer when the
request goes. <kbd>Esc</kbd> in the dock gives the keyboard back to the
composer, as from the thread, and answers nothing. In an ask that stands
over the window it gives the keyboard back to where it was before. An answer
there gives the keyboard back to the pane in use. When such an ask goes by
itself with the keyboard in it, the card of the ask that takes its place gets
the keyboard, or the pane in use where none does. The
model's menu opens from its button and is walked with the arrows, <kbd>Enter</kbd>
picking and <kbd>Esc</kbd> closing it. The choice under the pointer takes
the keyboard, so the pointer and the arrows move one mark, and the keyboard
going anywhere else, by a shortcut or a press, puts the menu away and stays
where it went.

The slash, files and emoji menus never take the keyboard: the composer
keeps it and names the marked row to a screen reader, says how many rows
there are or that none match, and the arrows, <kbd>Tab</kbd>,
<kbd>Enter</kbd> and <kbd>Esc</kbd> act on the menu only while it is open
with something in it. A key that is part of a composition, as an input
method makes one, goes to the composition. While the agent is still
starting, <kbd>Enter</kbd> sends nothing, so a command is not sent as text
before the agent can take it.

Every shortcut the app claims works from the composer as from anywhere else.
Find goes to the pane that holds the keyboard: from an in-Chord
session's composer, thread or dock it finds in the conversation, from the
editor in the file, and from a list pane it filters the files, in editor
mode as in agent mode, where the editor and the conversation stand side
by side. In a terminal session's pane it stays the terminal's.

Find's bar comes before the thread for <kbd>Tab</kbd>: its field, then
the previous and the next match, which are passed over while nothing
matches, then its close, each a stop of its own. Its arrows and close
leave the keyboard in the field when clicked. While the bar is open the
keyboard can go anywhere in the pane and the bar stays; closing it gives
the keyboard back where it was before it came to the bar, or to the
composer, but only when the bar had it. A screen reader hears the count
once it settles, once for each change, and the field names it.

## A page in the browser

A page shown in the embedded browser is a native view of its own, not part
of the app's page, and once a person clicks into it the keyboard is the
page's: every key reaches it, the same as a real browser tab. The app takes
back only what it always takes back, Escape and its own shortcuts, and lets
the rest through untouched, Cmd+C and Cmd+V among them. Clicking into a
page counts as focusing the changes pane, since that is where the tab
lives, but it does not pull the keyboard there the way pressing
Cmd+3 would: the page keeps it until Escape or a shortcut takes it back. Linux
does the same with Ctrl in Cmd's place; on Windows a page keeps every key.

## Focus follows the pointer down, not the hover

A pane takes focus on pointer down and on focus-in, never on hover. Hover
focus in a three-pane layout means typing into whichever pane the mouse
drifted over.

Focusing a pane by key puts the keyboard where that pane takes it:
<kbd>Cmd</kbd><kbd>2</kbd> lands in the agent's terminal,
<kbd>Cmd</kbd><kbd>4</kbd> in whichever shell of the panel was last used,
and <kbd>Cmd</kbd><kbd>1</kbd> and <kbd>Cmd</kbd><kbd>3</kbd> on the list
panes' own cursors, except that <kbd>Cmd</kbd><kbd>3</kbd> in editor mode
lands in the editor.

A dialog, the settings, the remote picker or the sessions to resume, holds
the keyboard while it is up. When it closes, the pane that had the keyboard
takes it back where it was: the cursor in a list pane stays on its row, and
typing goes into the terminal again without a click.

## The list panes are one tab stop each

The sessions pane and the file tree are each a single tab stop with a cursor
inside. <kbd>↑</kbd> and <kbd>↓</kbd> move the cursor, <kbd>Home</kbd> and
<kbd>End</kbd> jump, in the file tree <kbd>Page Up</kbd> and
<kbd>Page Down</kbd> move it a view of rows at a time, <kbd>Enter</kbd> does
what a click on the row does, and
the cursor only shows while the keyboard is in the pane. A click puts the
cursor on what was clicked; focusing the pane by key starts it over from the
session you are in, else your project, or the selected file. Everything in
the sessions pane is on that cursor, the order and menu
buttons on its title row, the field that opens go to and the
new-session button included, the menus' items walked with the arrows while
one is open. The machine row is one stop after the new-session button.
Left and Right walk the buttons. Enter picks a computer or opens the
menu of those that did not fit. <kbd>Delete</kbd> closes the project under the cursor, and
moves the session under it into its project's Earlier fold, as the row's ×
does. A finished session another one started moves to Done under its
starter. A row with no × is left alone. On the line a moved row leaves,
<kbd>Enter</kbd> is Undo and <kbd>Delete</kbd> steps to the next row that has ×. The menu key, or <kbd>Shift</kbd><kbd>F10</kbd>,
opens the menu of the session under the cursor, as a right click on its row
does.

In the sessions pane, <kbd>←</kbd> folds an open group or moves up to
its parent. <kbd>→</kbd> opens a folded group or moves to its first row.
For example, from a session another session started, the first Left goes
to the starter, the next folds its sessions, and another goes to the project.
On a [project](reference/sessions.md#collapsing-a-project), Enter picks
the name. The arrows leave the session on screen alone.

Confirming a session moves the keyboard into the agent, so
<kbd>Cmd</kbd><kbd>1</kbd>, <kbd>↓</kbd>, <kbd>Enter</kbd>, type is the whole
flow. The tree opens the file in the viewer and keeps the keyboard, because
the next thing is usually another file.

The tree's cursor goes on through the folds under it, a plugin's rows among
them. A plugin's row that has facts opens like a folder: <kbd>→</kbd> opens
it, <kbd>←</kbd> closes it, and <kbd>Enter</kbd> does either, as a click
does. Its facts are read, not walked, so <kbd>↓</kbd> goes on to the next
row. Rows opened stay open while the cursor moves on, several at once.

## The editor

In editor mode the panes keep their keys where they now stand:
<kbd>Cmd</kbd><kbd>1</kbd> is the sessions pane, peeked over the files when
the window has folded it, <kbd>Cmd</kbd><kbd>2</kbd> the agent on the right,
and <kbd>Cmd</kbd><kbd>4</kbd> the terminal panel. <kbd>Cmd</kbd><kbd>3</kbd>
is the files pane, which holds the tree and the editor: it lands in the
editor, or the tree with nothing open, and pressed again from the editor it
goes to the tree, and from the tree back to the editor. In the Vim preset
the same holds for <kbd>h</kbd>, <kbd>k</kbd>, <kbd>l</kbd> and <kbd>j</kbd>.

The view shortcut walks the tab's views, Edit, Diff and Preview. The viewer's
shortcut, <kbd>Cmd</kbd><kbd>D</kbd>, does nothing for the app in editor mode;
the viewer's Edit button and the switch are the ways between the modes.

The editor is a text field of the app's own, and while it has the keyboard
it keeps what a text field needs. <kbd>Esc</kbd> is its: it closes find and
drops extra cursors, and the keyboard stays. Every shortcut on an arrow key is
its too, moving or selecting, so <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>↓</kbd>
selects to the end of the file there rather than stepping sessions, and
<kbd>Cmd</kbd><kbd>D</kbd> selects the next occurrence of what is selected.
<kbd>Tab</kbd> indents. The other shortcuts are the app's as anywhere, and
<kbd>Cmd</kbd><kbd>F</kbd> finds in the file there, and in the
conversation from an in-Chord session beside it, as
[a session in Chord](#a-session-in-chord) says.

Save works from anywhere in editor mode but a terminal: from the tree as
well as the editor, and from an in-Chord session's composer, which is a
text field with no use for it. A terminal keeps its shortcut, since on Windows
and Linux <kbd>Ctrl</kbd><kbd>S</kbd> is the process's. On macOS a shortcut the
page lets through reaches the [File menu](editor.md#the-file-menu), whose
items carry the same shortcuts, so <kbd>Cmd</kbd><kbd>S</kbd> saves from a
terminal too. With the keyboard in a browser tab's page, Save is the app's
only in editor mode; outside it it reaches the menu as from anywhere else.
Close closes the tab in front from anywhere in editor mode, as
[closing what is in front](#closing-what-is-in-front) says.

<kbd>Cmd</kbd><kbd>N</kbd> starts an untitled file in the editor and a
session in agent mode. It is the app's from anywhere on macOS, a terminal
included, since a terminal has no use for Cmd. On Windows and Linux a terminal keeps
<kbd>Ctrl</kbd><kbd>N</kbd>, the shell's next line of history, and the
shortcut is the app's everywhere else: the editor, the tree, the lists, the
palette and an in-Chord session's composer. The settings say so beside the
two actions. One with <kbd>Shift</kbd> or <kbd>Alt</kbd> added works from a
terminal too.

<kbd>Esc</kbd> in the tree, the sessions pane or an in-Chord session's
composer with no turn running hands the keyboard back to the editor, where
typing resumes in this mode, and
puts away what the agent presented in the editor's place. Opening a file from
the tree keeps the keyboard in the tree for the next file, as it does for
the viewer; a click on a tab, a new file made, or the Edit button gives it to
the editor.

The name field in the tree, the row menu and the confirm strips over the
editor and the tree hold the keyboard while they are up: the arrows walk the
menu, <kbd>Enter</kbd> picks or makes, <kbd>Esc</kbd> backs out, and the
strips start on Cancel. When they go, the keyboard goes back to the tree,
the editor or the tab row it came from.

## The status bar

The allowance in the [status bar](reference/layout.md#the-status-bar) is window
chrome: a press on it leaves the pane focus where it was. The popover it
opens takes the keyboard itself and holds it while it is up. <kbd>Escape</kbd>,
<kbd>Enter</kbd>, <kbd>Space</kbd> or a press elsewhere puts it away, and the
keyboard goes back where it was before it opened, the composer or a terminal
included. A shortcut that moves the keyboard elsewhere, such as one to another
pane, puts it away and leaves the keyboard where the shortcut sent it. A change
of the window's size leaves it open, above its control. The allowance is a
stop of its own, WebKit included, and opens on <kbd>Enter</kbd> or
<kbd>Space</kbd>. <kbd>Tab</kbd> or <kbd>Shift</kbd><kbd>Tab</kbd> in the
popover puts it away and stops on the allowance. Where the popover offers
Refresh and it can be pressed, <kbd>Tab</kbd> first puts the keyboard on
Refresh, and <kbd>Shift</kbd><kbd>Tab</kbd> there takes it back to the
popover; <kbd>Enter</kbd> or <kbd>Space</kbd> on Refresh reads without
putting the popover away. Refresh greyed while it reads, or for a minute
after a read, is passed over.

The bar is drawn along the window's foot but comes after the panes and
before the terminal panel in the walk: the panel ends in a shell, which
keeps Tab, so a walk that reaches the panel has passed the bar, whether the
panel is open or not. A terminal or the editor may still stand before the
bar and keep Tab, so <kbd>Cmd</kbd><kbd>5</kbd> puts the keyboard on the
bar's first control from anywhere, in either mode; with nothing in the bar
to take it, the bar says so. The pane keeps the focus while the keyboard is
on the bar, and <kbd>Escape</kbd> on one of its controls gives the keyboard
back to that pane.

## What focus looks like

The focused pane is marked in the accent, its title with it, and the status
bar names it when there is room; which part of the pane carries the mark is
the look's, in [settings](reference/settings.md#theme): in the modern look an edge
along the top of the pane's card, ending square in its rounded corners, or
under the sessions pane's header, which has no card, on the same line; in the
terminal look the box's own border. An unfocused agent pane shows a hollow
cursor, the terminal convention.