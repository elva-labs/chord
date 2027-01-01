# Sessions

A session is one agent at work in one project. From the sessions menu, [open a folder, make a project or clone a repository](reference/sessions.md#opening-and-creating-projects) on this computer or another machine in your account. Start a session in it or resume one the agent had there before. Several projects and sessions run at once, and switching between them stops nothing. Everything below is described in full in the [sessions reference](reference/sessions.md).

Click the arrow before a project to [collapse it](reference/sessions.md#collapsing-a-project) without leaving the session on screen. Its dot shows the most urgent activity and the number beside it counts sessions waiting for you. Click the name to go to the project. While the session on screen is folded away, its project's name is marked.

On Windows and Linux, use Ctrl in place of Cmd unless a shortcut
specifies otherwise.

## Starting and closing

- Press Cmd+Shift+P and choose **New session**, or use the plus beside
  a project. Press Enter to accept the choices shown.
- Choose **Change** to pick a harness, account, way to run or
  [Codex profile](reference/sessions.md#codex-profiles). Use **As** to
  pick an agent or team. With **Agents and teams** off, you can choose
  a [workflow](reference/settings.md#workflows).
- Use Cmd+P to go to a session or project. Type a finished child’s
  name or id to find it.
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

When the agent leaves a line for you, it shows under the row's name, with the model the session runs on and the Codex profile it runs under, if any. A session you have not looked at since it changed is marked unread. Stopping it yourself leaves the mark unchanged. With the window in the background, a system notification says when a session starts waiting for you ([notifications](reference/settings.md#notifications)). <kbd>Cmd</kbd><kbd>.</kbd> goes to the next session that needs you.

In a conversation an agent can leave a question when it needs you to go on. Reading the row leaves the question in place. Send a message to settle it.

How well the dot keeps up depends on the harness and on whether [hooks](hooks.md) are on: [what a row says](reference/sessions.md#what-a-row-says) has the detail.

## Picking a project

Looking around moves nothing in the list: opening a session or a project leaves every row where it is. A session you write in goes up inside its project. The projects are put in order, last used first, when Chord starts and when you pick Last used in the order menu.

A click on a project's header, or a pick of it in go to, puts the project in front without opening a session, so nothing unread is read by looking. Pick a session from its rows, or ask for a new one. The session already on screen stays when it is drawn under that project. The [reference](reference/sessions.md) has the detail.

## Active and inactive

A project you have not used for a week folds under Inactive at the foot of the pane. A project folds by itself only while no session under it runs or waits for you. Move to Inactive, in a project's menu, folds it there at once, and sessions at rest under it go on running. While a session works, waits for you or is unread, the item is disabled and says which. The span is a [setting](reference/settings.md#sessions). See [active and inactive](reference/sessions.md#active-and-inactive).

## Past sessions

The main sessions you ran in a project before are behind its **Earlier** line. Click one to resume it. It stays there until you write in it. Chord remembers which Earlier lines are open. A quiet row folds into Earlier after 14 days. With more than three quiet rows the first two stand. A session that runs, asks or is unread stays visible, as does its starter. Earlier counts older sessions too, including ones run from a plain terminal.

Open **Done** under a starter to see its finished sessions. They stay out of Earlier even when their starter is gone. The past sessions dialog also finds them by name or id. See [past sessions](reference/sessions.md#past-sessions).

When the app starts again, the sessions that were open come back as rows with the time they had, and the one on screen resumes. Each session on this machine that was running when the app quit or stopped unexpectedly resumes by itself, with a line in its thread saying it was stopped for the restart. When Chord was quit with a newer version already installed, as after `brew upgrade`, a turn the agent was at work on goes on by itself: Chord sends the agent one message asking it to, and the row says `Went on after the update`. A question or permission with choices comes back on its card, with what was picked and typed; its answer then goes to the agent as your message. A session another session started comes back under its starter, and a line sent to it starts it. When Chord cannot tell which conversation was last, the row offers to retry or resume the one it shows with the narrower limits. The computer running the session keeps its permission mode or policy across restarts. A reopened window can keep a narrower choice than the server's when it cannot tell which came last. See [after a restart](reference/sessions.md#after-a-restart).

## Chats

A chat is a conversation with an agent that belongs to no project. A round bubble sits over the foot of the sessions pane, including when it is folded, or at the start of the status bar in compact mode. A click opens the chat asking first, then one with an unread answer, then the chat used last. Its tooltip names that chat. Only asking uses the accent on the bubble; an unread answer has a small accent dot.

Press Cmd+Shift+C on macOS or Ctrl+Shift+M on Windows and Linux to
toggle the chat window. With the window focused, Cmd+N starts a chat
and Cmd+K [opens the chat list](reference/sessions.md#finding-a-chat)
(Cmd+Shift+K with the Vim preset). Use Ctrl in place of Cmd on Windows and Linux.
Open the chat in the middle from its header and choose **Float** to
bring it back.

Chats share a [local folder](reference/sessions.md#the-chats-folder).
Before the first message, use the account chip to [pick a login and
harness](reference/sessions.md#starting-a-chat).

## Following the session

The changes pane follows the session on screen. When the agent moves into a git worktree, the pane shows the changes there and says so in its header. See [following the session](reference/sessions.md#following-the-session).

## Sessions in Chord

Choose **In Chord** for a conversation or **In a terminal** for the
harness’s own interface in [Settings](reference/settings.md#sessions).
When the harness supports both, use the [row menu](reference/sessions.md#session-row-menu)
to reopen the conversation the other way.

In Chord, answer [questions and permissions](reference/sessions.md#permissions-and-questions)
above the composer. Use **Agent or team** in the plus menu to choose a
role. Type [`/`](reference/sessions.md#slash-commands-and-skills) for
commands and skills, [`@`](reference/sessions.md#mentioning-files) for
project files or [`!`](reference/sessions.md#running-a-command) to run
a shell command yourself.

When Claude Code or Codex reports a session limit with a future reset
time, **Continue when it resets** can schedule an automatic resume. See [account limits](integrated.md#account-limits).

Claude Code sometimes records a reply as thinking. Chord [recognizes these replies](reference/sessions.md#sessions-in-chord) and shows them between the steps of the work, including on the phone.

When an agent works through a list, press [the line above the message box](reference/sessions.md#the-agents-steps) to see all its steps. Once the line leaves, the list opens in the conversation.

In Claude Code, Antigravity CLI and Codex, [MCP apps](reference/sessions.md#mcp-apps) appear below the folded work. Chord's own `present_app` starts the app automatically. Choose Open to run an app from another server. Views fetched through Codex can ask to call another tool.

In Codex, choose **Review…** from the plus menu or enter `/review`
to [review a branch, commit or uncommitted changes](reference/sessions.md#reviewing-code-with-codex).

To branch off without changing the original, wait for the turn to finish
and choose **Fork** in the row menu or **Fork this conversation** in the
command palette. Claude Code and Codex also offer **Fork from here**
before earlier messages. See [forking a conversation](reference/sessions.md#forking-a-conversation).

### When the setting is switched

Sessions already open move to the new way once they are at rest, with their conversation. A single session can be reopened the other way from its row's menu, with Reopen as a conversation or Reopen in a terminal. See [when the setting is switched](reference/sessions.md#when-the-setting-is-switched).

## Subagents on the rail

A Claude Code or Codex session in Chord shows its subagents under its row while they run, each with what it was asked to do and its state. A Codex subagent's row opens its own conversation, read only, with Esc to go back. See [subagents on the rail](reference/sessions.md#subagents-on-the-rail).

## Names

A row reads `New session` until something names it: the harness's title, a name you give it through the harness's rename command, or the first words of your first message, passing over a line that is only a link or a path. A session drawn as a conversation is then named by its agent in its first turn, once, in a few words about what it is for, the first words holding until that name arrives, across a restart too; a name you or a starting session gave stays. See [names](reference/sessions.md#names).

## Accounts

With [accounts](reference/settings.md#accounts) set up, each project runs under one, named on its header, and a new session can be started under another. See [accounts](reference/sessions.md#accounts).

## Notes

Each session keeps short notes of its conversation through the app: a brief of what is being built, a note whenever something settles, and open items, one line each for what is still owed, until each is done or dropped. See [notes](reference/sessions.md#notes).

### Going on from the notes

Conversations that go on share one row across restarts and windows, with their earlier conversations readable from it. The core keeps that relationship with the session record.

A Claude Code, Codex or Antigravity CLI conversation that is large and has gone cold, past its prompt cache, goes on from its notes in a fresh conversation rather than being read again whole. A move to another login always counts as cold. With notes on, the size limit is 100,000 tokens. An agent that cannot resume across logins uses the notes even for a shorter conversation. A Claude Code conversation another session started goes on from its notes once its context reaches the figure started sessions compact at, in place of compacting. The first message that is not a command carries the briefing once, even when it comes from a phone. Until the fresh conversation is spoken to, Resume whole in the row's menu reads the earlier conversation again. With notes switched off in the settings every stored conversation is resumed whole. A row whose conversation was never stored, as a fresh one that nothing was said to, goes on with the last one before it that was, or fresh, and a conversation row says so in its thread. See [going on from the notes](reference/sessions.md#going-on-from-the-notes).

## Secrets

Enter a requested secret in the masked field on the session card.
The agent gets its name and can run commands that use it. A lock on the
row means the session holds a secret. Open **Secrets** in the row menu
or search for **Forget** and the name in the command palette.
See [secrets](reference/sessions.md#secrets) for what commands can access.

## Goals

Once a conversation has started, choose **Goal…** from the plus menu
or type `/goal` followed by the objective. Set a token budget where
available, then choose **Set goal**. Open the [goal line](reference/sessions.md#the-goal-line)
above the composer to see progress, edit the objective or pause work.
Use `/goal clear` to remove it. See [goals](reference/sessions.md#goals)
for how each harness checks completion.

## Dropping files

A file dropped on a terminal types its path there. Dropped on a session in Chord, an image goes with the next message and any other file appears as a card for its path. A drop anywhere in the quick chats window goes to the chat shown there. The list and bubble ignore drops. See [dropping files](reference/sessions.md#dropping-files).

## Sessions on other machines

With [account access](reference/settings.md#chord-account) and another computer signed in, [pick a computer](reference/sessions.md#sessions-on-other-machines)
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

To move work between desktops, keep both awake and connected.

- Use [Move here](reference/sessions.md#moving-a-session-here) in the
  row menu or command palette to bring work to this computer.
- Use **Move to** in the row menu or [Move this session to…](reference/sessions.md#moving-a-session-to-another-machine)
  in the palette to send it elsewhere.
- Use **Take back** on the source computer to [cancel a pending move](reference/sessions.md#holding-a-session-for-a-move).
  After arrival, **Undo** remains available until work continues.

Claude Code, Codex and Antigravity CLI can move conversations.
Antigravity CLI requires the same resolved folder path on both computers.
Check the prompt for files that would stay behind or a change of login.
