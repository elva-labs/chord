# Sessions

[Open a project](reference/sessions.md#opening-and-creating-projects)
and click the plus beside its name to start working with an agent.
Each session keeps its own conversation. You can switch between sessions
without stopping work.

## Starting and closing

Press Enter to accept the starting choices. To pick a different
harness, login or [Codex profile](reference/sessions.md#codex-profiles),
choose **Change**. Use **As** to pick an agent or team.

Press Cmd+P to find a session or project. Use Ctrl instead of Cmd on
Windows and Linux.

- Click **×** to put a session away. It can keep working.
- To end the run, right-click the row and choose **Stop session**.
  You can [resume it later](reference/sessions.md#closing-a-session).

## What a row says

The dot says how recently the session was active and what it waits on:

| Dot | Means |
| --- | --- |
| Green | Active in the last 4 days |
| Accent | Waiting for you |
| Ringed | Waiting for an answer or permission |
| Yellow | Last active more than 4 days ago |
| Grey | Done or ended |

Press Cmd+. to jump to the next session that needs you. A question
stays open until you answer it. See [row indicators](reference/sessions.md#what-a-row-says)
and [notifications](reference/settings.md#notifications).

## Picking a project

Click a project name to see its sessions without marking any as read.
Click its arrow to [fold the list](reference/sessions.md#collapsing-a-project).
The number beside the project tells you how many sessions need you.

## Active and inactive

By default, quiet projects move to **Inactive** after a week. Change
**Fold inactive projects after** in **Settings** › **Sessions**.
See [when a project folds](reference/sessions.md#active-and-inactive).

## Past sessions

Open **Earlier** under a project to resume a [past session](reference/sessions.md#past-sessions).
Open **Done** under a session to see work it started.

Chord restores open rows [after a restart](reference/sessions.md#after-a-restart).
When it cannot identify the latest conversation, the row offers recovery
options.

## Chats

Click the chat bubble to talk to an agent outside a project.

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

Click the [steps above the composer](reference/sessions.md#the-agents-steps)
to see the agent’s progress. When a tool offers an interactive view,
choose **Open** to [use it in the conversation](reference/sessions.md#mcp-apps).

In Codex, choose **Review…** from the plus menu or enter `/review`
to [review a branch, commit or uncommitted changes](reference/sessions.md#reviewing-code-with-codex).

To branch off without changing the original, wait for the turn to finish
and choose **Fork** in the row menu or **Fork this conversation** in the
command palette. Claude Code and Codex also offer **Fork from here**
before earlier messages. See [forking a conversation](reference/sessions.md#forking-a-conversation).

### When the setting is switched

[Open sessions switch](reference/sessions.md#when-the-setting-is-switched)
when you return to them between turns.

## Subagents on the rail

Claude Code and Codex show running [subagents](reference/sessions.md#subagents-on-the-rail)
under their session. Click a Codex subagent to read its conversation.
Press Esc to return.

## Names

A new row starts as **New session**. The first message helps identify
it until the agent supplies a [name](reference/sessions.md#names).
A name you choose takes priority.

## Accounts

The project header shows which [account](reference/sessions.md#accounts)
new sessions use. Choose **Change** when starting a session to use another.

## Notes

Right-click a session and choose **Show notes** to read its brief,
decisions and [open items](reference/sessions.md#notes).

### Going on from the notes

After a long break, Chord can [continue from a briefing](reference/sessions.md#going-on-from-the-notes).
Scroll up to read the earlier conversation. To return to it, choose
**Resume whole** in the row menu before sending another message.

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
