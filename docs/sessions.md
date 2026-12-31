# Sessions

A session is one agent at work in one project. From the sessions menu, [open a folder, make a project or clone a repository](reference/sessions.md#opening-and-creating-projects) on this computer or another machine in your account. Start a session in it or resume one the agent had there before. Several projects and sessions run at once, and switching between them stops nothing. Everything below is described in full in the [sessions reference](reference/sessions.md).

Click the arrow before a project to [collapse it](reference/sessions.md#collapsing-a-project) without leaving the session on screen. Its dot shows the most urgent activity and the number beside it counts sessions waiting for you. Click the name to go to the project. While the session on screen is folded away, its project's name is marked.

## Starting and closing

- Every new session starts in the command palette, <kbd>Shift</kbd><kbd>Cmd</kbd><kbd>P</kbd>. A project's New session and the + open it there with the project chosen. One line says what the session starts on, such as `Claude Code · in Chord`, and <kbd>Enter</kbd> starts it. Change picks another harness, whether it runs in Chord or in a terminal, another account or, while agents and teams are off, workflow, and for Codex a [profile](reference/sessions.md#codex-profiles) where the account has any. With agents on, a session in Chord starts as the agent last picked in the project, and As picks another agent or a team for it to lead. Picked where sessions start in a terminal, an agent or a team starts in Chord that once.
- <kbd>Cmd</kbd><kbd>P</kbd> goes to a session or project. Type a finished child’s name or id to find it.
- Change opens on the way in use, so <kbd>Enter</kbd> keeps it. The way you pick is kept for the project until you switch the setting. New session in Chord or New session in a terminal in the palette starts one the other way at once.
- The × on a row moves the session into its project's Earlier fold, where it stays until it is active again. Opening it leaves it there. Nothing is stopped or deleted. Undo stands in the row's place while you are in the list. A finished session that another one started moves to Done under its starter instead. Stop session in the row's menu ends it, wherever it runs, and keeps it among the project's past sessions, with Resume in its place. Closing a project stops local sessions and leaves remote sessions started by another window or device running.
- Closing asks first when it would lose unsaved edits or stop a shell that is still running something.

## What a row says

The dot says how recently the session was active and what it waits on:

| Dot | Means |
| --- | --- |
| Green | Active in the last 4 days |
| Accent | Waiting for you |
| Ringed | Waiting for an answer or permission |
| Yellow | Last active more than 4 days ago |
| Grey | Done or ended |

A row's time is when the session was last active: when you last wrote to it or its agent last worked a turn. Bringing a session back, a quit and a start, and moving it between projects do not change it. A working session breathes and reads `now`, and the other states above win over the colour of the age.

In All, a tag names the machine a remote session runs on. A child running elsewhere has a laptop icon that names its machine on hover.

When the agent leaves a line for you, it shows under the row's name, with the model the session runs on and the Codex profile it runs under, if any. A session you have not looked at since it changed is marked unread. Stopping it yourself leaves the mark unchanged. With the window in the background, a system notification says when a session starts waiting for you ([notifications](settings.md#notifications)). <kbd>Cmd</kbd><kbd>.</kbd> goes to the next session that needs you.

In a conversation an agent can leave a question when it needs you to go on. Reading the row leaves the question in place. Send a message to settle it.

How well the dot keeps up depends on the harness and on whether [hooks](hooks.md) are on: [what a row says](reference/sessions.md#what-a-row-says) has the detail.

## Picking a project

Looking around moves nothing in the list: opening a session or a project leaves every row where it is. A session you write in goes up inside its project. The projects are put in order, last used first, when Chord starts and when you pick Last used in the order menu.

A click on a project's header, or a pick of it in go to, puts the project in front without opening a session, so nothing unread is read by looking. Pick a session from its rows, or ask for a new one. The session already on screen stays when it is drawn under that project. The [reference](reference/sessions.md) has the detail.

## Active and inactive

A project you have not used for a week folds under Inactive at the foot of the pane. A project folds by itself only while no session under it runs or waits for you. Move to Inactive, in a project's menu, folds it there at once, and sessions at rest under it go on running. While a session works, waits for you or is unread, the item is disabled and says which. The span is a [setting](settings.md#sessions). See [active and inactive](reference/sessions.md#active-and-inactive).

## Past sessions

The main sessions you ran in a project before are behind its **Earlier** line. Click one to resume it. It stays there until you write in it. Chord remembers which Earlier lines are open. A quiet row folds into Earlier after 14 days. With more than three quiet rows the first two stand. A session that runs, asks or is unread stays visible, as does its starter. Earlier counts older sessions too, including ones run from a plain terminal.

Open **Done** under a starter to see its finished sessions. They stay out of Earlier even when their starter is gone. The past sessions dialog also finds them by name or id. See [past sessions](reference/sessions.md#past-sessions).

When the app starts again, the sessions that were open come back as rows with the time they had, and the one on screen resumes. Each session on this machine that was running when the app quit or stopped unexpectedly resumes by itself, with a line in its thread saying it was stopped for the restart. When Chord was quit with a newer version already installed, as after `brew upgrade`, a turn the agent was at work on goes on by itself: Chord sends the agent one message asking it to, and the row says `Went on after the update`. A question or permission with choices comes back on its card, with what was picked and typed; its answer then goes to the agent as your message. A session another session started comes back under its starter, and a line sent to it starts it. When Chord cannot tell which conversation was last, the row offers to retry or resume the one it shows with the narrower limits. The computer running the session keeps its permission mode or policy across restarts. A reopened window can keep a narrower choice than the server's when it cannot tell which came last. See [after a restart](reference/sessions.md#after-a-restart).

## Chats

A chat is a conversation with an agent that belongs to no project. A round bubble sits over the foot of the sessions pane, including when it is folded, or at the start of the status bar in compact mode. A click opens the chat asking first, then one with an unread answer, then the chat used last. Its tooltip names that chat. Only asking uses the accent on the bubble; an unread answer has a small accent dot.

The chat opens in a 400 by 520 window, 8 pixels above the bubble, or above the status bar in compact mode. It gives up height to fit the app. Clicking outside leaves it open and keeps its draft. Shift+Cmd+C (Ctrl+Shift+M off macOS) shows it or puts it away when it has the keyboard. In the window, Cmd+N starts a chat and Cmd+K opens its searchable list. Escape closes a menu or stops a turn first, and at rest puts the window away. The header opens the chat in the middle; Float brings it back. A terminal chat opens in the middle.

New chat in the palette starts one in the window. Every past chat is reachable from its list or Cmd+P. A chat can start sessions in projects with the same tools any session has. Something presented appears as a card with Open, leaving the window in place.

Every chat runs in one shared folder on this machine, never on a remote. A chat starts there without being asked to trust the folder while it holds only Chord's hooks. When it holds files Chord did not write that change what an agent does, such as a `CLAUDE.md`, the window names them once at start, and every chat asks before it starts and names them again. See [chats](reference/sessions.md#chats) and [the chats folder](reference/sessions.md#the-chats-folder).

## Following the session

The changes pane follows the session on screen. When the agent moves into a git worktree, the pane shows the changes there and says so in its header. See [following the session](reference/sessions.md#following-the-session).

## Sessions in Chord

A session runs either in a terminal, with the harness's own interface, or in Chord, as a conversation the window draws itself. Which one is a setting for each harness, [sessions](settings.md#sessions), in Chord to begin with on a new install. Either way the harness's own login, settings, skills and MCP servers apply, and the conversation is the same one: a session started one way resumes the other.

In Chord, the agent's questions with choices dock over the composer. A permission offers Allow once, Allow for this session and Don't allow, each answered by its number key, with more behind More. A message you send while Claude Code or Codex waits on a question of its own is your reply to it, and the question closes. With Antigravity the question stays open and the message waits for the turn to end. Its slash commands work, and images and files can go with a message. A turn stopped at the usage limit says when the limit resets, and Claude Code and Codex conversations can Continue when it resets. When it goes on, by itself or because you wrote to it, the agent is given the message the limit cut short and the messages you sent after it that went unanswered, word for word and in order, with their images, also once the app was quit and opened again. The [reference](reference/sessions.md#sessions-in-chord) has the detail, and [sessions in Chord](integrated.md) how the harnesses are driven. The + on the composer picks an [agent](settings.md#agents) for the session to work as.

Claude Code sometimes records a reply as thinking. Chord [recognizes these replies](reference/sessions.md#sessions-in-chord) and shows them between the steps of the work, including on the phone.

When an agent works through a list, press [the line above the message box](reference/sessions.md#the-agents-steps) to see all its steps. Once the line leaves, the list opens in the conversation.

In Claude Code, Antigravity CLI and Codex, [MCP apps](reference/sessions.md#mcp-apps) appear below the folded work. Chord's own `present_app` starts the app automatically. Choose Open to run an app from another server. Views fetched through Codex can ask to call another tool.

A conversation at rest can be forked into a new session that goes on from it while the original stays as it was: from its end with Fork in the row's menu or the palette, and for Claude Code and Codex from before one of your messages with Fork from here. The fork opens at the top of the project under the same name with a fork glyph, and each thread says where the other goes on. See [the reference](reference/sessions.md#sessions-in-chord) and [forking](integrated.md#forking).

### When the setting is switched

Sessions already open move to the new way once they are at rest, with their conversation. A single session can be reopened the other way from its row's menu, with Reopen as a conversation or Reopen in a terminal. See [when the setting is switched](reference/sessions.md#when-the-setting-is-switched).

## Subagents on the rail

A Claude Code or Codex session in Chord shows its subagents under its row while they run, each with what it was asked to do and its state. A Codex subagent's row opens its own conversation, read only, with Esc to go back. See [subagents on the rail](reference/sessions.md#subagents-on-the-rail).

## Names

A row reads `New session` until something names it: the harness's title, a name you give it through the harness's rename command, or the first words of your first message, passing over a line that is only a link or a path. A session drawn as a conversation is then named by its agent in its first turn, once, in a few words about what it is for, the first words holding until that name arrives, across a restart too; a name you or a starting session gave stays. See [names](reference/sessions.md#names).

## Accounts

With [accounts](settings.md#accounts) set up, each project runs under one, named on its header, and a new session can be started under another. See [accounts](reference/sessions.md#accounts).

## Notes

Each session keeps short notes of its conversation through the app: a brief of what is being built, a note whenever something settles, and open items, one line each for what is still owed, until each is done or dropped. See [notes](reference/sessions.md#notes).

### Going on from the notes

Conversations that go on share one row across restarts and windows, with their earlier conversations readable from it. The core keeps that relationship with the session record.

A Claude Code, Codex or Antigravity CLI conversation that is large and has gone cold, past its prompt cache, goes on from its notes in a fresh conversation rather than being read again whole. A move to another login always counts as cold. With notes on, the size limit is 100,000 tokens. An agent that cannot resume across logins uses the notes even for a shorter conversation. A Claude Code conversation another session started goes on from its notes once its context reaches the figure started sessions compact at, in place of compacting. The first message that is not a command carries the briefing once, even when it comes from a phone. Until the fresh conversation is spoken to, Resume whole in the row's menu reads the earlier conversation again. With notes switched off in the settings every stored conversation is resumed whole. A row whose conversation was never stored, as a fresh one that nothing was said to, goes on with the last one before it that was, or fresh, and a conversation row says so in its thread. See [going on from the notes](reference/sessions.md#going-on-from-the-notes).

## Secrets

An agent that needs a password, a token or a key asks Chord for it by name, and the session shows a card with a masked field. The value the user types there goes to the core and stays in its memory for that session; the agent gets only the name, and runs commands with it through Chord, which hides the value in what they print. The row shows a lock while the session holds one, and Secrets in the row's menu forgets it. See [secrets](reference/sessions.md#secrets).

## Goals

A conversation can have a goal it works towards until it is met, kept by Chord with the conversation so it survives a resume and a restart. It is set, cleared, paused and resumed through Chord, and run by the harness's own goals or by Chord's judge, as the harness's description says. A Codex goal is Codex's own, set in a session running in Chord, and one set in Codex's own terminal shows once the conversation is resumed in Chord. Chord's judge checks after each turn with a small model on a harness the user is signed in to, and sends the session on until the goal is met, up to five tries in a row; it runs every Antigravity CLI goal, and a `/goal` typed in `agy`'s own terminal is `agy`'s and not one Chord keeps. See [goals](reference/sessions.md#goals).

Once a conversation has begun, Goal under the composer's plus, or `/goal` with the objective after it, opens a small form above the composer for every harness that runs goals. Where the harness keeps a budget of tokens for a goal, the form takes one too, and the line measures what is spent against it. The budget is the goal's total, so Raise budget keeps what was spent and takes only a larger figure. Set, the goal is one quiet line in that place: the objective and the tokens and time spent on it, or a word for where it stands, such as Paused, Met, Stuck, Stopped after 5 tries or Budget spent, with Resume, Raise budget or Clear beside it where they apply. A session that leads a team's run shows the run and the goal in one box, the run on top. Opened, it shows the objective whole, who checks it, the last check that found it not met, the tries in a row, and Edit, Pause or Resume, and Clear goal. The thread marks where the goal was set, paused, resumed, met, stopped or cleared, or its budget changed, and folds each turn's checks into one line that opens on them. A goal met or stopped short says so on its row until the session is read. See [the goal line](reference/sessions.md#the-goal-line).

## Dropping files

A file dropped on a terminal types its path there. Dropped on a session in Chord, an image goes with the next message and any other file appears as a card for its path. A drop anywhere in the quick chats window goes to the chat shown there. The list and bubble ignore drops. See [dropping files](reference/sessions.md#dropping-files).

## Sessions on other machines

With another computer in the account, [pick a computer](reference/sessions.md#sessions-on-other-machines)
below search to see its projects and sessions. The number beside it
counts sessions that ask or are unread. All combines matching projects.
The + and the pane's project menu work on the chosen computer, or here
with All selected.

Before the first message in a new conversation, pick its computer beside
the title. The draft goes along. Send waits for the chosen computer
to be ready. Cancel leaves the draft unsent. For a new conversation or a move,
Chord [opens or clones the project](reference/sessions.md#choosing-a-computer)
on the chosen computer first.

Select a session to [open its live
conversation](reference/sessions.md#opening-a-session-on-its-machine)
where it runs. Both windows can follow and answer the same turn.
You can write while the agent starts. The latest messages appear first.
Find reads the remaining pages.
An asleep or offline machine shows its last list dimmed. You can open the conversation once the machine returns.

To bring a session to this machine, choose Move here in the menu of the
tag that names its machine, in the row's menu or in the command palette. A Claude Code, Codex or
Antigravity CLI conversation moves with its work, into this checkout or a
new worktree. Antigravity CLI needs the same folder on both machines. A
running turn finishes first, unless you choose Move now. One line above the
composer says how the move stands. A dialog asks about files that would
stay behind or an agent or account missing here. After Install or Sign in,
the line lets you cancel or reopen the question until the move resumes
automatically. Undo moves the session
back until work goes on here, such as your first message from any device.
The agent is told in one line what came along, and a question or permission
it waited on comes back on its card.

To send a session to another machine, choose Move to in its row's menu or
Move this session to… in the command palette and pick the machine. One that cannot take it is grey and says why. A machine
missing the session's account stays available so you can choose another
account there. The line follows the move, and queued messages go along,
as do words not sent yet. The row keeps its place and says when the move
needs an answer or fails. When the session on screen moves, Chord opens
it live and selects it on the other computer. All stays selected if you
were looking at All. The tagged row under this computer opens the same
session, even after a restart. Removing that row leaves the session
running on the other computer. You can keep typing during a brief
reconnect. While the machine sleeps, you can read the last copy and
see your draft. The session turns live again when the machine returns.
Until your first message there, Undo on either computer brings the
session back with your unsent draft.
See [moving a session to another machine](reference/sessions.md#moving-a-session-to-another-machine).

In either direction, notes travel with the session when both machines
support it and have notes on. A conversation waiting for its briefing
moves with the earlier conversation it needs when available. Otherwise
the newest stored conversation moves. When both machines edited the
brief independently, the older brief becomes a note. The arrival line
says when command history stayed behind. It reports missing notes when
the session record has room for the warning. Without a stored
conversation the session stays where it is.

Chord asks about a missing account before cloning
when it can check the account in advance. When known, the question and
arrival line say whether the whole conversation comes along or the
session goes on from its notes. The earlier messages stay readable either
way. After a restart, Try again checks a stopped move afresh.

Both desktops must be awake and reachable. Chord can clone the git
project on the other computer when needed. The source [holds the
session](reference/sessions.md#holding-a-session-for-a-move) and sends a
fresh encrypted copy through the account. Take back there cancels a
pending move. Chord deletes the copies made for a move once it settles.

When the account does not answer, Chord goes on asking until it knows
where the session is. Such a move with no project in use appears under
Waits on you at the foot of the sessions pane, above the chat bubble. A
session on its way back takes no message here until the account answers. See
[moving a session here](reference/sessions.md#moving-a-session-here).
